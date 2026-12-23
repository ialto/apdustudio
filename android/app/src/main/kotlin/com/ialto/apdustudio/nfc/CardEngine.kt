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
import kotlin.random.Random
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
     * A card found and connected through the class that serves it, under its number: [limits],
     * those of its `card` message; [shown], an ISO-DEP card's, [frames] and [storage] a storage
     * card's; [atMs], when. [told]: announced, to the links and the faceplate; a card laid is,
     * once it stayed [settleMs]. [replacing]: found again in place of a card told, which is lost
     * if this one goes before it settled. [failedAtMs]: when a command failed with the card still
     * there.
     */
    private class Activation(
        val number: Long,
        val found: FoundCard,
        val limits: Limits,
        val shown: NfcLimits?,
        val cause: Cause,
        val atMs: Long,
        val replacing: Boolean,
        val frames: FrameLimits? = null,
        val storage: StorageCard? = null,
    ) {
        var told = false
        var failedAtMs: Long? = null

        /** Until when the phone leaves out its own check of this storage card (§8.2), on [nanoTime]'s clock. */
        var quietUntilNs = 0L
    }

    /**
     * The command in flight: [queued] while it waits for the NFC service (behind a presence
     * check, say), [closer] while it is in a call to the card's class, [closed] once the phone
     * closed that.
     */
    private class Flight {
        var cancelled = false
        var started = false
        var queued: Job? = null
        var closer: (() -> Unit)? = null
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

    /**
     * The keys LOAD KEYS loaded, for the link only (§8.5): dropped as a link starts and as it
     * ends, with a storage card's sector authenticated and its session (§8.7).
     */
    private val keys = Keys()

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
        linkEnds()
        listener(ReaderMessage(_reader.value))
        current?.takeIf { it.told }?.let { listener(announce(it, Cause.ARRIVED)) }
        listeners += listener
        return {
            listeners -= listener
            linkEnds()
        }
    }

    /** A link ended, or another began: what was the link's goes (§8.5, §8.7). */
    private fun linkEnds() {
        keys.clear()
        current?.let { activation ->
            activation.storage?.linkEnded()
            activation.quietUntilNs = 0
        }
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
        // The check may start a storage card anew: the sector it had authenticated goes (§8.5).
        activation.storage?.presenceChecked()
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
        val apdu = command.apdu.toByteArray()
        if (apdu.size > limits.maxCommand || (ApduForm.of(apdu).extended && !limits.extended)) return refused(Outcome.TOO_LONG)
        activation.storage?.let { storage -> return runStorage(command, apdu, activation, storage, flight) }
        val port = activation.found.isoDep ?: return refused(Outcome.NO_CARD)
        if (Pcsc.isClassFf(apdu)) return Response(command.id, Outcome.OK, Bytes(Pcsc.answerIsoDep(apdu, activation.found.facts)), 0)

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
        flight.closer = port::close
        val result = call((nfcTimeout + TRANSCEIVE_MARGIN_MS).toLong()) { port.transceive(apdu, nfcTimeout) }
        flight.closer = null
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

    /**
     * A command for a storage card (§8.5 to §8.7): the phone answers it itself, calling the
     * card's class as [storage] needs, within the command's NFC timeout (§9.3). It ends `ok`
     * with the phone's answer, a call that failed with the card still there saying so in its
     * status word; or as the card or the NFC service ends it ([StorageEnded]).
     */
    private suspend fun runStorage(command: Command, apdu: ByteArray, activation: Activation, storage: StorageCard, flight: Flight): Response {
        val port = activation.found.storage ?: return Response(command.id, Outcome.NO_CARD, null, 0)
        val reach = Reach(activation, port, flight, ApduForm.nfcTimeout(command.timeout, apdu))
        val answer = try {
            storage.answer(apdu, reach)
        } catch (e: StorageOutOfTime) {
            // The NFC timeout passed between two calls: no other, the card still there (§9.3).
            Pcsc.sw(0x6F00)
        } catch (e: StorageEnded) {
            when (e.outcome) {
                // The NFC service holds a newer tag for the card: told at once, before the response (§9.4).
                Outcome.STALE -> {
                    cardOut()
                    take(settle = false)
                }
                Outcome.LOST -> {
                    cardOut()
                    // Gone after a silence as long as the NFC timeout: it may only have kept silent,
                    // and one phone finds it again only this way (§9.3).
                    if (e.cycle) scope.launch { nfcCalls.withLock { if (current == null) restartReaderMode() } }
                }
                // Not connected, the card still there: connected again, a new activation (§9.3).
                Outcome.FAILED, Outcome.INTERRUPTED -> if (current === activation) connectAgain(activation)
                Outcome.NFC_STUCK -> stuck()
                else -> Unit
            }
            return Response(command.id, e.outcome, null, reach.us)
        }
        // Closed as the card answered: the activation has ended all the same (§9.4).
        if (flight.closed && current === activation) connectAgain(activation)
        // What the script has under way, the phone's own check leaves alone for a while (§8.2).
        activation.quietUntilNs = nanoTime() + storage.quietMs * 1_000_000
        return Response(command.id, Outcome.OK, Bytes(answer), reach.us)
    }

    /**
     * The calls of one storage card's command (§9.3): together within its [nfcTimeout], each
     * with the class's limit in force, never beyond what is left of that; and Android's
     * exceptions read by the card's presence alone: a call failing with the card still there
     * doesn't end the command, and none ends it as a time out. [us]: the calls that reached the
     * card, together.
     */
    private inner class Reach(
        private val activation: Activation,
        private val port: StoragePort,
        private val flight: Flight,
        private val nfcTimeout: Int,
    ) : StorageReach {
        var us = 0L
            private set
        private var first: Long? = null

        override suspend fun <T> call(timerUs: Long?, work: suspend StoragePort.(limitMs: Int?) -> T): T? {
            if (flight.cancelled) {
                // Stopped before any call: nothing went to the card. Between two: no other call,
                // and the activation ends, as when a call is closed (§9.4).
                if (first == null) throw StorageEnded(Outcome.CANCELLED)
                flight.closed = true
                port.close()
                throw StorageEnded(Outcome.INTERRUPTED)
            }
            if (flight.closed) throw StorageEnded(Outcome.INTERRUPTED)
            val start = nanoTime()
            val since = first ?: start.also { first = it }
            val elapsedMs = ((start - since) / 1_000_000).toInt()
            // Once the NFC timeout has passed, no other call (§9.3).
            if (elapsedMs >= nfcTimeout) throw StorageOutOfTime()
            val limit = port.ownTimeoutMs?.let { own ->
                // A timer longer than the class's own limit raises it, to the millisecond above (§8.7).
                val raised = timerUs?.let { ((it + 999) / 1000).coerceAtMost(Int.MAX_VALUE.toLong()).toInt() }?.takeIf { it > own } ?: own
                minOf(raised, nfcTimeout - elapsedMs).coerceAtLeast(1)
            }
            flight.closer = port::close
            val result = this@CardEngine.call((nfcTimeout + TRANSCEIVE_MARGIN_MS - elapsedMs).toLong()) { port.work(limit) }
            flight.closer = null
            val end = nanoTime()
            us += (end - start) / 1000
            if (result is Call.Stuck) throw StorageEnded(Outcome.NFC_STUCK)
            if (flight.closed) {
                // The card answered as the phone closed the call: the answer stands, and no call follows.
                return (result as? Call.Done)?.value ?: throw StorageEnded(Outcome.INTERRUPTED)
            }
            val failure = when (result) {
                is Call.Done -> return result.value
                is Call.Failed -> result.failure
                Call.Stuck -> throw StorageEnded(Outcome.NFC_STUCK)
            }
            if (failure == NfcFailure.STALE) throw StorageEnded(Outcome.STALE)
            // Within a short deadline, so that the command stays inside ApduStudio's (§9.3). No
            // answer in time: the card is out, and looked for again, as after a time out; the
            // NFC service is stuck only past a call's own deadline, which the cycle would find.
            val present = when (val check = this@CardEngine.call(WARY_CHECK_MS) { activation.found.tag.isPresent() }) {
                is Call.Done -> check.value
                is Call.Failed -> false
                Call.Stuck -> throw StorageEnded(Outcome.LOST, cycle = true)
            }
            // A card gone after it kept silent as long as the NFC timeout: lost, and looked for again.
            if (!present) throw StorageEnded(Outcome.LOST, cycle = failure != NfcFailure.NOT_CONNECTED && Classify.timedOut(end - since, nfcTimeout))
            // Not connected: nothing went to the card, which is connected again (§9.3).
            if (failure == NfcFailure.NOT_CONNECTED) throw StorageEnded(Outcome.FAILED)
            return null
        }
    }

    /** Closes the connection a command is in: its call to the card's class ends (§9.4). */
    private fun close(flight: Flight) {
        val closer = flight.closer ?: return
        flight.closed = true
        closer()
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
        val replacing = current?.let { it.told || it.replacing } == true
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
        val isoDep = card.isoDep?.takeIf { card.facts.served == Served.ISO_DEP && (card.facts.tech == Tech.A || card.facts.tech == Tech.B) }
        val storage = card.storage?.takeIf { card.facts.served.storage }
        val connected = when {
            isoDep != null -> call(SERVICE_MS) { isoDep.connect() }
            storage != null -> call(SERVICE_MS) { storage.connect() }
            else -> return false
        }
        when (connected) {
            Call.Stuck -> {
                stuck()
                return false
            }
            is Call.Failed -> return false
            is Call.Done -> Unit
        }
        val activation = if (isoDep != null) {
            val limits = Limits(isoDep.maxTransceiveLength.coerceIn(MIN_COMMAND, Codec.MAX_COMMAND), isoDep.extended)
            // The phone's limits are ISO-DEP's: a storage card's go in its `card` message only (§6.1).
            _limits.value = limits
            Activation(next++, card, limits, NfcLimits(isoDep.maxTransceiveLength, isoDep.extended, isoDep.defaultTimeoutMs), cause, nowMs(), replacing)
        } else {
            val frames = FrameLimits(storage!!.maxTransceiveLength.coerceIn(1, Codec.MAX_FRAME), storage.ownTimeoutMs)
            // The longest command: the longest transparent exchange, whose frame is the longest (§8.7).
            val limits = Limits(frames.maxFrame + EXCHANGE_AROUND, true)
            val interpreter = StorageCard(card.facts, frames.maxFrame, keys)
            Activation(next++, card, limits, null, cause, nowMs(), replacing, frames, interpreter)
        }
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
            // Activated again without leaving, the card is in place since it came.
            val since = (s.card as? CardState.InPlace)?.sinceMs?.takeIf { activation.cause == Cause.RESET } ?: activation.atMs
            val info = CardInfo(activation.found.facts, message.atr!!.toByteArray(), shown, activation.frames)
            s.copy(card = CardState.InPlace(info, since, activation.number), limits = shown ?: s.limits)
        }
        if (activation.cause == Cause.ARRIVED) _events.tryEmit(CardEvent.ARRIVED)
    }

    private fun nowMs() = nanoTime() / 1_000_000

    /** The card of [activation], whose connection the phone closed, connected again (§9.3, §9.4). */
    private suspend fun connectAgain(activation: Activation) {
        if (_reader.value != ReaderState.READY || !activate(activation.found, Cause.RESET)) cardOut()
    }

    /**
     * A card not told yet is checked once it stayed [settleMs], and told if it is there; then
     * every [presenceMs] (a second) the card is checked, while no command is in flight and no
     * storage card holds what a script has under way (§8.2).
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
                if (flight == null && !quiet()) checkPresence()
            }
        }
    }

    /**
     * The card is a storage card whose sector, session or transparent exchange the phone's own
     * check might disturb (§8.2): a card that left meanwhile is found lost at the next command, or
     * by the check once the time has passed.
     */
    private fun quiet(): Boolean = current?.let { it.storage != null && nanoTime() < it.quietUntilNs } == true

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
        if (lost) {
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
        val isoDep = card.served == Served.ISO_DEP
        fun of(tech: Tech, bytes: ByteArray?) = bytes?.takeIf { card.tech == tech }?.let(::Bytes)
        return CardMessage(
            state = CardWord.IN,
            card = activation.number,
            cause = cause,
            tech = card.tech,
            uid = Bytes(card.uid),
            atr = Bytes(Pcsc.atr(card)),
            historical = if (isoDep) of(Tech.A, card.historical ?: ByteArray(0)) else null,
            atqa = of(Tech.A, card.atqa),
            sak = of(Tech.A, card.sak),
            applicationData = of(Tech.B, card.applicationData),
            protocolInfo = of(Tech.B, card.protocolInfo),
            pmm = of(Tech.F, card.pmm),
            systemCode = of(Tech.F, card.systemCode),
            dsfid = of(Tech.V, card.dsfid),
            responseFlags = of(Tech.V, card.responseFlags),
            limits = activation.limits,
            maxFrame = activation.frames?.maxFrame,
            // Optional facts: left out rather than sent empty (§6.1).
            hiLayerResponse = if (isoDep) of(Tech.B, card.hiLayerResponse?.takeIf { it.isNotEmpty() }) else null,
            storageClasses = StorageClass.entries.filter { it in card.storage }.ifEmpty { null },
        )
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
         * The deadline of that check, and of the check after a storage card's call failed: with
         * the call before or after it, within the NFC timeout plus 2 s, the command stays inside
         * ApduStudio's deadline, the NFC timeout plus 5 s (§9.3). Past it, the card is out, as
         * after a time out, and looked for again.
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

        /** What the longest transparent exchange puts around its frame: a storage card's `max_command` is `max_frame` and this (§6.1). */
        const val EXCHANGE_AROUND = 30
    }
}
