// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import com.ialto.apdustudio.link.Bytes
import com.ialto.apdustudio.link.CardMessage
import com.ialto.apdustudio.link.CardWord
import com.ialto.apdustudio.link.Cause
import com.ialto.apdustudio.link.Codec
import com.ialto.apdustudio.link.Command
import com.ialto.apdustudio.link.Limits
import com.ialto.apdustudio.link.LinkReader
import com.ialto.apdustudio.link.Message
import com.ialto.apdustudio.link.Outcome
import com.ialto.apdustudio.link.ReaderMessage
import com.ialto.apdustudio.link.ReaderState
import com.ialto.apdustudio.link.Reset
import com.ialto.apdustudio.link.Response
import com.ialto.apdustudio.link.StorageClass
import com.ialto.apdustudio.link.Tech
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.random.Random

/**
 * The card under the phone, as the link sees it: reader mode, activations and their numbers
 * (§8.2), commands with their time limits and outcomes (§9), Reset (§10.2); and as the
 * faceplate shows it ([status], [events]), linked or not. Its state lives on [scope], which runs
 * on one thread. The calls to the NFC service go through [nfc] one at a time, each within its
 * deadline: past it, the NFC service is taken as stuck.
 */
class CardEngine(
    private val scope: CoroutineScope,
    private val nfc: NfcReaderPort,
    /** Nanoseconds, never set back: how long a command takes, and the faceplate's times (in ms). */
    private val nanoTime: () -> Long,
    /** The first activation's number: random, so that no number of the last run names a card of this one. */
    firstNumber: Long = Random.nextLong(1, 1L shl 31),
    /** The phone's limits, as a card of an earlier run gave them (§6.1). */
    keptLimits: Limits? = null,
    /** How often it checks that the card is there, while no command runs: a debug build may set it ([Tuning]). */
    private val presenceMs: Long = PRESENCE_MS,
    /** How long a card laid stays before it is told: [SETTLE_MS]; 0, at once. */
    private val settleMs: Long = SETTLE_MS,
    /** What a debug build logs of failed commands and of the checks after them; null, nothing. */
    private val wary: ((Wary) -> Unit)? = null,
) : LinkReader {
    /** A note for a debug build's log: a command failed, a check after it, the command after the check. */
    sealed interface Wary {
        /** A command failed after [afterMs] with [failure]; the check that followed saw [seen] in [checkMs]; [outcome]. */
        class Failed(val failure: NfcFailure, val afterMs: Long, val seen: Seen?, val checkMs: Long?, val outcome: Outcome) : Wary

        /** Before a command, [sinceMs] after a failure, the check saw [seen] in [checkMs]. */
        class Check(val sinceMs: Long, val seen: Seen, val checkMs: Long) : Wary

        /** The command sent after that check gave [outcome] in [ms]; [shortenedTo]: its NFC timeout, when shortened. */
        class Sent(val outcome: Outcome, val ms: Long, val shortenedTo: Int? = null) : Wary
    }

    /** What a check of the card saw: there, gone, the call failed, or it passed its deadline. */
    enum class Seen { PRESENT, GONE, FAILED, LATE }

    /**
     * A card found, under its number; [limits] and [shown] when it is connected through ISO-DEP;
     * [atMs], when. [told]: announced, to the links and the faceplate; a card laid is, once it
     * stayed [settleMs]. [replacing]: found again in place of a card told, which is lost if this
     * one goes before it settled. [failedAtMs]: when a command failed with the card still there.
     */
    private class Activation(
        val number: Long,
        val found: FoundCard,
        val limits: Limits?,
        val shown: NfcLimits?,
        val cause: Cause,
        val atMs: Long,
        val replacing: Boolean,
    ) {
        var told = false
        var failedAtMs: Long? = null
    }

    /**
     * The command in flight: [queued] while it waits for the NFC service (behind a presence
     * check, say), [port] while it is in `transceive`, [closed] once the phone closed that.
     */
    private class Flight {
        var cancelled = false
        var started = false
        var queued: Job? = null
        var port: IsoDepPort? = null
        var closed = false
        /** Sent after a check of the card, a command failing before: a debug build notes how it went. */
        var checked = false
        /** Its NFC timeout, when shortened after a failure. */
        var shortenedTo: Int? = null
    }

    private val _foreground = MutableStateFlow(false)
    override val foreground: StateFlow<Boolean> = _foreground.asStateFlow()

    private val _reader = MutableStateFlow(ReaderState.AWAY)

    /** The reader's state, as the link said it last. */
    val reader: StateFlow<ReaderState> = _reader.asStateFlow()

    private val _card = MutableStateFlow<CardMessage?>(null)

    /** The card found, as the link announced it last; null for none. */
    val card: StateFlow<CardMessage?> = _card.asStateFlow()

    private val _limits = MutableStateFlow(keptLimits)

    /** The limits of the last card connected: Android gives them only with a card (§6.1). */
    val limits: StateFlow<Limits?> = _limits.asStateFlow()

    private val _status = MutableStateFlow(ReaderStatus(power = nfc.power))

    /** What the faceplate shows of the reader and its card. */
    val status: StateFlow<ReaderStatus> = _status.asStateFlow()

    private val _events = MutableSharedFlow<CardEvent>(extraBufferCapacity = 8, onBufferOverflow = BufferOverflow.DROP_OLDEST)

    /** A card came, or was lost: for the sound, the vibration and TalkBack. */
    val events: SharedFlow<CardEvent> = _events.asSharedFlow()

    /** When the card laid, not told yet, will have stayed long enough to be (ms, on [nanoTime]'s clock). */
    val settlesAtMs: Long? get() = current?.takeIf { !it.told }?.let { it.atMs + settleMs }

    private var next = firstNumber
    private val listeners = mutableListOf<(Message) -> Unit>()

    /** Held by each piece of work that calls the NFC service: one at a time. */
    private val nfcCalls = Mutex()
    private var current: Activation? = null

    /** The card reader mode found last, not taken yet. */
    private var found: FoundCard? = null

    /** A card in the field whose facts don't fit a `card` message: shown, announced to no PC, watched until it leaves. */
    private var unfit: FoundCard? = null

    /** Set while a reset waits for the card to be found again. */
    private var awaited: CompletableDeferred<FoundCard>? = null
    private var flight: Flight? = null
    private var presence: Job? = null
    private var readerMode = false

    /** Reader mode went off and on once for a card found that couldn't be connected. */
    private var restartedForConnect = false

    /** The app came on the screen: reader mode on, if NFC is. */
    fun resumed() {
        _foreground.value = true
        scope.launch { nfcCalls.withLock { start() } }
    }

    /** The app left the screen: `card` `out`, `reader` `away`, then reader mode off (§11.2). */
    fun paused() {
        _foreground.value = false
        end(ReaderState.AWAY)
        scope.launch { nfcCalls.withLock { stop() } }
    }

    /** NFC was turned on or off in the settings. */
    fun powerChanged() {
        _status.update { it.copy(power = nfc.power) }
        if (nfc.power == NfcPower.ON) {
            scope.launch {
                nfcCalls.withLock {
                    readerMode = false
                    start()
                }
            }
        } else {
            // Android turns reader mode off with NFC.
            readerMode = false
            if (_foreground.value) end(ReaderState.NFC_OFF)
        }
    }

    override fun attach(listener: (Message) -> Unit): () -> Unit {
        listener(ReaderMessage(_reader.value))
        current?.takeIf { it.told }?.let { listener(announce(it, Cause.ARRIVED)) }
        listeners += listener
        return { listeners -= listener }
    }

    override suspend fun command(command: Command): Response {
        val flight = Flight()
        this.flight = flight
        try {
            return coroutineScope {
                val work = async {
                    nfcCalls.withLock {
                        flight.started = true
                        run(command, flight).also { r -> if (flight.checked) wary?.let { it(Wary.Sent(r.outcome, r.us / 1000, flight.shortenedTo)) } }
                    }
                }
                flight.queued = work
                try {
                    work.await()
                } catch (e: CancellationException) {
                    // The caller's own cancellation goes on; a cancel before the NFC service answers at once.
                    ensureActive()
                    Response(command.id, Outcome.CANCELLED, null, 0)
                }
            }
        } finally {
            if (this.flight === flight) this.flight = null
        }
    }

    /** §9.4: a command still waiting ends at once, cancelled; one in `transceive` is closed. */
    override fun cancel() {
        val flight = flight ?: return
        flight.cancelled = true
        if (!flight.started) flight.queued?.cancel() else close(flight)
    }

    override suspend fun reset(reset: Reset): Response = nfcCalls.withLock {
        // A card not told yet is none the PC can name.
        val activation = current?.takeIf { it.told }
        if (_reader.value != ReaderState.READY || activation == null) return@withLock Response(reset.id, Outcome.NO_CARD, null, 0)
        if (activation.number != reset.card) return@withLock Response(reset.id, Outcome.STALE, null, 0)
        // A card that takes no APDUs has no activation that a reset can name, as for a command.
        if (activation.limits == null) return@withLock Response(reset.id, Outcome.NO_CARD, null, 0)
        val start = nanoTime()
        fun response(outcome: Outcome) = Response(reset.id, outcome, null, (nanoTime() - start) / 1000)
        presence?.cancel()
        activation.found.tag.close()
        found = null
        val awaited = CompletableDeferred<FoundCard>()
        this.awaited = awaited
        try {
            if (!restartReaderMode()) {
                cardOut()
                return@withLock response(if (_reader.value == ReaderState.NFC_STUCK) Outcome.NFC_STUCK else Outcome.NO_CARD)
            }
            val again = withTimeoutOrNull(RESET_WAIT_MS) { awaited.await() }
            when {
                again != null && _reader.value == ReaderState.READY && activate(again, Cause.RESET) -> response(Outcome.OK)
                _reader.value == ReaderState.NFC_STUCK -> response(Outcome.NFC_STUCK)
                else -> {
                    cardOut()
                    response(Outcome.NO_CARD)
                }
            }
        } finally {
            this.awaited = null
        }
    }

    /** Whether the card is still there: `card` `out` if it isn't (§8.2). */
    suspend fun checkPresence() = nfcCalls.withLock {
        val activation = current ?: return@withLock checkUnfit()
        when (val present = call(SERVICE_MS) { activation.found.tag.isPresent() }) {
            is Call.Done -> if (!present.value) cardOut() else if (!activation.told) tell(activation)
            is Call.Failed -> cardOut()
            Call.Stuck -> stuck()
        }
    }

    private suspend fun run(command: Command, flight: Flight): Response {
        fun refused(outcome: Outcome) = Response(command.id, outcome, null, 0)
        if (flight.cancelled) return refused(Outcome.CANCELLED)
        // A card not told yet is none the PC can name.
        val activation = current?.takeIf { it.told }
        if (_reader.value != ReaderState.READY || activation == null) return refused(Outcome.NO_CARD)
        if (activation.number != command.card) return refused(Outcome.STALE)
        val limits = activation.limits
        val port = activation.found.isoDep
        // A card that takes no APDUs has no activation that a command can name.
        if (limits == null || port == null) return refused(Outcome.NO_CARD)
        val apdu = command.apdu.toByteArray()
        if (Pcsc.isClassFf(apdu)) return Response(command.id, Outcome.OK, Bytes(classFf(activation.found, apdu)), 0)
        if (apdu.size > limits.maxCommand || (ApduForm.of(apdu).extended && !limits.extended)) return refused(Outcome.TOO_LONG)

        // A card that a command failed on is often being lifted: it may still answer, then be
        // gone, and a command to a card gone takes its whole time. So for a while the phone checks
        // that it is there before sending it the next command; gone, it is out (§8.2).
        val failedAt = activation.failedAtMs?.takeIf { nowMs() - it < WARY_MS }
        if (failedAt != null) {
            val since = nowMs() - failedAt
            val checkStart = nanoTime()
            val present = call(WARY_CHECK_MS) { activation.found.tag.isPresent() }
            wary?.let { it(Wary.Check(since, seen(present), (nanoTime() - checkStart) / 1_000_000)) }
            when (present) {
                is Call.Done -> if (!present.value) {
                    cardOut()
                    return refused(Outcome.NO_CARD)
                }
                is Call.Failed -> {
                    cardOut()
                    return refused(Outcome.NO_CARD)
                }
                // No answer within its short deadline: as after a time out, the card is out, and
                // reader mode goes off and on after the response, to find it again if it is there.
                // The NFC service is stuck only past a call's own deadline (§9.3).
                Call.Stuck -> {
                    cardOut()
                    scope.launch { nfcCalls.withLock { if (current == null) restartReaderMode() } }
                    return refused(Outcome.NO_CARD)
                }
            }
            if (flight.cancelled) return refused(Outcome.CANCELLED)
            flight.checked = true
        }

        // A reading command, as the PC marks it, sent while the phone is wary of the card, gets a
        // shorter NFC timeout: a card being lifted may pass the check, then not answer. Cut, it
        // is a time out, and only what an activation's end loses is lost (§9.3). Any other
        // command keeps its whole time, so that a write is never cut short.
        val asked = ApduForm.nfcTimeout(command.timeout, apdu)
        val shortened = if (failedAt != null && command.reading) {
            ApduForm.nfcTimeout(minOf(command.timeout, WARY_TIMEOUT_MS), apdu).takeIf { it < asked }
        } else {
            null
        }
        flight.shortenedTo = shortened
        val nfcTimeout = shortened ?: asked
        val start = nanoTime()
        flight.port = port
        val result = call((nfcTimeout + TRANSCEIVE_MARGIN_MS).toLong()) { port.transceive(apdu, nfcTimeout) }
        flight.port = null
        val after = nanoTime() - start
        fun response(outcome: Outcome, answer: ByteArray? = null) =
            Response(command.id, outcome, answer?.let(::Bytes), after / 1000, nfcTimeout = shortened.takeIf { outcome == Outcome.TIMEOUT })

        if (result is Call.Stuck) {
            stuck()
            return response(Outcome.NFC_STUCK)
        }
        if (flight.closed) {
            // Once the phone has closed the connection, the activation has ended, whatever
            // transceive gave (§9.4): the card is connected again, or it is out.
            if (current === activation) connectAgain(activation)
            val answer = (result as? Call.Done)?.value
            return if (answer != null) response(Outcome.OK, answer) else response(Outcome.INTERRUPTED)
        }
        val failure = when (result) {
            is Call.Done -> return response(Outcome.OK, result.value)
            is Call.Failed -> result.failure
            Call.Stuck -> return response(Outcome.NFC_STUCK)
        }
        var seen: Seen? = null
        var checkMs: Long? = null
        val outcome = when {
            failure == NfcFailure.STALE -> Outcome.STALE
            failure != NfcFailure.NOT_CONNECTED && Classify.timedOut(after, nfcTimeout) -> Outcome.TIMEOUT
            else -> {
                val checkStart = nanoTime()
                val present = call(SERVICE_MS) { activation.found.tag.isPresent() }
                seen = seen(present)
                checkMs = (nanoTime() - checkStart) / 1_000_000
                when (present) {
                    is Call.Done -> Classify.outcome(failure, after, nfcTimeout, present.value)
                    is Call.Failed -> Classify.outcome(failure, after, nfcTimeout, presentAfter = false)
                    Call.Stuck -> {
                        stuck()
                        return response(Outcome.NFC_STUCK)
                    }
                }
            }
        }
        wary?.let { it(Wary.Failed(failure, after / 1_000_000, seen, checkMs, outcome)) }
        when (outcome) {
            Outcome.STALE -> {
                // The NFC service holds a newer tag for the card: reader mode found it again. It
                // lay there through the command: told at once, before the response (§9.4).
                cardOut()
                take(settle = false)
            }
            Outcome.TIMEOUT -> {
                cardOut()
                // One phone measured found the card again only so (§9.3); after the response.
                scope.launch { nfcCalls.withLock { if (current == null) restartReaderMode() } }
            }
            Outcome.LOST -> cardOut()
            Outcome.FAILED -> if (failure == NfcFailure.NOT_CONNECTED) connectAgain(activation) else activation.failedAtMs = nowMs()
            else -> Unit
        }
        return response(outcome)
    }

    private fun seen(present: Call<Boolean>): Seen = when (present) {
        is Call.Done -> if (present.value) Seen.PRESENT else Seen.GONE
        is Call.Failed -> Seen.FAILED
        Call.Stuck -> Seen.LATE
    }

    private fun classFf(found: FoundCard, apdu: ByteArray): ByteArray =
        Pcsc.answerClassFf(apdu, found.facts)

    /** Closes the connection a command is in: its `transceive` ends (§9.4). */
    private fun close(flight: Flight) {
        val port = flight.port ?: return
        flight.closed = true
        port.close()
    }

    /** Reader mode found a card: a reset waiting takes it, or it is announced. */
    private fun onCard(card: FoundCard) {
        awaited?.let { if (it.complete(card)) return }
        found = card
        scope.launch { nfcCalls.withLock { take() } }
    }

    /**
     * Takes the card reader mode found last, if any: the card before it, if any, has ended.
     * [settle]: the card is told once it stayed, as one laid is.
     */
    private suspend fun take(settle: Boolean = true) {
        val card = found ?: return
        found = null
        if (_reader.value != ReaderState.READY) return
        // The card before it left, came back or gave its place: no loss to count. Found again,
        // the faceplate looks for it while the new one settles.
        val replacing = current?.let { (it.told && it.limits != null) || it.replacing } == true
        cardOut(lost = false)
        if (replacing && settle && settleMs > 0) _status.update { it.copy(card = CardState.Looking(nowMs())) }
        dropUnfit()
        card.facts.unfit()?.let { why ->
            // Nothing a `card` message can carry: the person is told, the link isn't (§6.1).
            unfit = card
            _status.update { it.copy(card = CardState.Unfit(card.facts, why)) }
            watch()
            return
        }
        if (activate(card, Cause.ARRIVED, settle, replacing)) return
        if (_reader.value != ReaderState.READY) return
        // A card found that couldn't be connected: reader mode off and on, once.
        if (!restartedForConnect) {
            restartedForConnect = true
            restartReaderMode()
        } else {
            _status.update { it.copy(card = CardState.Unreachable) }
        }
    }

    /**
     * Connects to [card] and announces it under a new number, in place of the activation
     * current, which ended; false if it couldn't be connected.
     */
    private suspend fun activate(card: FoundCard, cause: Cause, settle: Boolean = true, replacing: Boolean = false): Boolean {
        val port = card.isoDep?.takeIf { card.facts.tech == Tech.A || card.facts.tech == Tech.B }
        var limits: Limits? = null
        var shown: NfcLimits? = null
        if (port != null) {
            when (call(SERVICE_MS) { port.connect() }) {
                Call.Stuck -> {
                    stuck()
                    return false
                }
                is Call.Failed -> return false
                is Call.Done -> {
                    limits = Limits(port.maxTransceiveLength.coerceIn(MIN_COMMAND, Codec.MAX_COMMAND), port.extended)
                    shown = NfcLimits(port.maxTransceiveLength, port.extended, port.defaultTimeoutMs)
                }
            }
            _limits.value = limits
        }
        val activation = Activation(next++, card, limits, shown, cause, nowMs(), replacing)
        current = activation
        restartedForConnect = false
        // A card laid is told once it stayed (§8.2): the flaps of laying it reach no PC. A card
        // connected again after a reset lay there already.
        if (cause != Cause.ARRIVED || !settle || settleMs == 0L) tell(activation)
        watch()
        return true
    }

    /** [activation] is announced: `card` to the links, the card to the faceplate, its arrival heard. */
    private fun tell(activation: Activation) {
        activation.told = true
        val message = announce(activation, activation.cause)
        emit(message)
        val shown = activation.shown
        _status.update { s ->
            val state = if (shown != null) {
                // Activated again without leaving, the card is in place since it came.
                val since = (s.card as? CardState.InPlace)?.sinceMs?.takeIf { activation.cause == Cause.RESET } ?: activation.atMs
                CardState.InPlace(CardInfo(activation.found.facts, message.atr!!.toByteArray(), shown), since, activation.number)
            } else {
                CardState.NotIsoDep(activation.found.facts)
            }
            s.copy(card = state, limits = shown ?: s.limits)
        }
        if (shown != null && activation.cause == Cause.ARRIVED) _events.tryEmit(CardEvent.ARRIVED)
    }

    private fun nowMs() = nanoTime() / 1_000_000

    /** The card of [activation], whose connection the phone closed, connected again (§9.3, §9.4). */
    private suspend fun connectAgain(activation: Activation) {
        if (_reader.value != ReaderState.READY || !activate(activation.found, Cause.RESET)) cardOut()
    }

    /**
     * A card not told yet is checked once it stayed [settleMs], and told if it is there; then
     * every [presenceMs] (a second) the card is checked, while no command is in flight (§8.2).
     */
    private fun watch() {
        presence?.cancel()
        presence = scope.launch {
            if (current?.told == false) {
                delay(settleMs)
                checkPresence()
            }
            while (true) {
                delay(presenceMs)
                if (flight == null) checkPresence()
            }
        }
    }

    /** Whether the card that didn't fit is still there; it goes from the faceplate once it left. */
    private suspend fun checkUnfit() {
        val card = unfit ?: return
        when (val present = call(SERVICE_MS) { card.tag.isPresent() }) {
            is Call.Done -> if (!present.value) dropUnfit()
            is Call.Failed -> dropUnfit()
            Call.Stuck -> stuck()
        }
    }

    /** The card that didn't fit, if any, is no longer shown. */
    private fun dropUnfit() {
        val card = unfit ?: return
        unfit = null
        presence?.cancel()
        presence = null
        card.tag.close()
        _status.update { if (it.card is CardState.Unfit) it.copy(card = CardState.None) else it }
    }

    /** The reader can no longer read: the command in flight ends, `card` `out`, `reader` [state]. */
    private fun end(state: ReaderState) {
        flight?.let(::close)
        dropUnfit()
        cardOut(lost = false)
        _status.update { it.copy(card = CardState.None) }
        setReader(state)
    }

    /** A call to the NFC service passed its deadline: `card` `out`, `reader` `nfc_stuck` (§9.3). */
    private fun stuck() {
        dropUnfit()
        cardOut(lost = false)
        _status.update { it.copy(card = CardState.None) }
        readerMode = false
        setReader(ReaderState.NFC_STUCK)
    }

    /**
     * The activation ends: `card` `out`. [lost]: the card left, or didn't come back, and the
     * faceplate looks for it; else what ended it says so.
     */
    private fun cardOut(lost: Boolean = true) {
        val activation = current ?: return
        current = null
        presence?.cancel()
        presence = null
        activation.found.tag.close()
        // A card gone before it settled was told to no one: nothing to take back, and its number
        // goes to the next card, as the PC would have it.
        if (!activation.told) {
            if (activation.number == next - 1) next--
            // Found again in place, then gone before it settled: the card told before it is lost,
            // its connection ended, as when it is lifted.
            if (lost && activation.replacing) lose()
            return
        }
        emit(CardMessage(CardWord.OUT, activation.number))
        if (lost && activation.limits != null) {
            lose()
        } else {
            _status.update { it.copy(card = CardState.None) }
        }
    }

    /** The card was lost: the faceplate looks for it and counts the loss; the loss is heard. */
    private fun lose() {
        val at = nowMs()
        _status.update { s -> s.copy(card = CardState.Looking(at), losses = (s.losses + at).filter { at - it <= LOSSES_KEPT_MS }) }
        _events.tryEmit(CardEvent.LOST)
    }

    /** Reader mode on, if the app is on the screen and NFC on. */
    private suspend fun start() {
        if (!_foreground.value) return
        if (nfc.power != NfcPower.ON) return setReader(ReaderState.NFC_OFF)
        if (readerMode && _reader.value == ReaderState.READY) return
        when (call(SERVICE_MS) { nfc.enable(::onCard) }) {
            is Call.Done -> {
                readerMode = true
                setReader(ReaderState.READY)
            }
            is Call.Failed -> if (nfc.power == NfcPower.ON) stuck() else setReader(ReaderState.NFC_OFF)
            Call.Stuck -> stuck()
        }
    }

    /** Reader mode off, once the app has left the screen. */
    private suspend fun stop() {
        if (_foreground.value || !readerMode) return
        readerMode = false
        // Out of view, nothing is shown of a call that doesn't come back: the next start tells.
        call(SERVICE_MS) { nfc.disable() }
    }

    /** Reader mode off and on (§9.3, §10.2); false if it isn't on after. */
    private suspend fun restartReaderMode(): Boolean {
        if (!_foreground.value || _reader.value != ReaderState.READY) return false
        if (readerMode) {
            readerMode = false
            if (call(SERVICE_MS) { nfc.disable() } is Call.Stuck) {
                stuck()
                return false
            }
        }
        if (call(SERVICE_MS) { nfc.enable(::onCard) } !is Call.Done) {
            stuck()
            return false
        }
        readerMode = true
        return true
    }

    private fun setReader(state: ReaderState) {
        _status.update {
            it.copy(power = nfc.power, readerMode = state == ReaderState.READY, notAnswering = state == ReaderState.NFC_STUCK)
        }
        if (_reader.value == state) return
        _reader.value = state
        emit(ReaderMessage(state))
    }

    private fun emit(message: Message) {
        if (message is CardMessage) _card.value = message.takeIf { it.state != CardWord.OUT }
        for (listener in listeners.toList()) listener(message)
    }

    /** The `card` message of [activation] (§6.1). */
    private fun announce(activation: Activation, cause: Cause): CardMessage {
        val card = activation.found.facts
        val inside = activation.limits != null
        fun of(tech: Tech, bytes: ByteArray?) = bytes?.takeIf { card.tech == tech }?.let(::Bytes)
        return CardMessage(
            state = if (inside) CardWord.IN else CardWord.OTHER,
            card = activation.number,
            cause = cause.takeIf { inside },
            tech = card.tech,
            uid = Bytes(card.uid),
            atr = if (inside) Bytes(atr(card)) else null,
            historical = if (inside) of(Tech.A, card.historical ?: ByteArray(0)) else null,
            atqa = of(Tech.A, card.atqa),
            sak = of(Tech.A, card.sak),
            applicationData = of(Tech.B, card.applicationData),
            protocolInfo = of(Tech.B, card.protocolInfo),
            pmm = of(Tech.F, card.pmm),
            systemCode = of(Tech.F, card.systemCode),
            dsfid = of(Tech.V, card.dsfid),
            responseFlags = of(Tech.V, card.responseFlags),
            limits = activation.limits,
            // Optional facts: left out rather than sent empty (§6.1).
            hiLayerResponse = if (inside) of(Tech.B, card.hiLayerResponse?.takeIf { it.isNotEmpty() }) else null,
            storageClasses = StorageClass.entries.filter { it in card.storage }.ifEmpty { null },
        )
    }

    /** The ATR the phone builds for a card that takes APDUs (§8.3). */
    private fun atr(card: CardFacts): ByteArray = if (card.tech == Tech.A) {
        Pcsc.atrTypeA(card.historical ?: ByteArray(0))
    } else {
        Pcsc.atrTypeB(card.applicationData ?: ByteArray(4), card.protocolInfo ?: ByteArray(3))
    }

    private sealed interface Call<out T> {
        class Done<T>(val value: T) : Call<T>

        class Failed(val failure: NfcFailure) : Call<Nothing>

        data object Stuck : Call<Nothing>
    }

    /** A call to the NFC service, within [deadlineMs] of its start (§9.3). */
    private suspend fun <T> call(deadlineMs: Long, work: suspend () -> T): Call<T> = withTimeoutOrNull<Call<T>>(deadlineMs) {
        try {
            Call.Done(work())
        } catch (e: CancellationException) {
            throw e
        } catch (e: NfcException) {
            Call.Failed(e.failure)
        } catch (e: RuntimeException) {
            // Something the Android side didn't map: a failure of the call, not the app's end.
            Call.Failed(NfcFailure.IO)
        }
    } ?: Call.Stuck

    companion object {
        /** The deadline of a call to the NFC service but `transceive`: reader mode, connecting, presence (§9.3). */
        const val SERVICE_MS = 5_000L

        /** What `transceive` may take past the NFC timeout (§9.3). */
        const val TRANSCEIVE_MARGIN_MS = 2_000

        /** How often the phone checks that the card is there (§8.2). */
        const val PRESENCE_MS = 1_000L

        /**
         * How long a card laid stays before the phone tells it (§8.2): a card laid or lifted may
         * be found and lost within a second, as the measurement on a Pixel 6 showed.
         */
        const val SETTLE_MS = 500L

        /** How long after a command failed, the card still there, the phone checks it before each command. */
        const val WARY_MS = 2_000L

        /**
         * The deadline of that check: with the `transceive` after it, within the NFC timeout plus
         * 2 s, the command stays inside ApduStudio's deadline, the NFC timeout plus 5 s (§9.3).
         * Past it, the card is out, as after a time out, and looked for again.
         */
        const val WARY_CHECK_MS = 1_000L

        /**
         * The card's time of a reading command sent in that while, at most: with the transfer's,
         * its NFC timeout, never longer than the one asked (§9.3).
         */
        const val WARY_TIMEOUT_MS = 1_500

        /** How long a reset waits for the card to be found again (§10.2). */
        const val RESET_WAIT_MS = 3_000L

        /** Losses are kept for a minute: the faceplate says how often in the last one. */
        const val LOSSES_KEPT_MS = 60_000L

        /** The shortest command: CLA, INS, P1, P2. */
        private const val MIN_COMMAND = 4
    }
}
