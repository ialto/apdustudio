// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/**
 * What the phone tells the person of the link (phone-link.md §3.1, §4, §7, §10.3). [case] names
 * the case, as the transcripts check it; [text] is the phone's own words.
 */
data class Told(val case: Case, val text: String) {
    enum class Case {
        NOT_A_CODE, NEWER, NOT_LOCAL, LOCAL_NETWORK, NO_PAIRING, WRONG_CODE, REFUSED, NO_ANSWER,
        PAIRING_STOPPED, FORGOTTEN, UPDATE_APP, UPDATE_PC, OTHER_KEY, UNREACHABLE, UNFINISHED, PROTOCOL, ENDED, NO_KEY, FAULT,
        UNANSWERED, CLOSED, AWAY,
    }

    companion object {
        val NOT_A_CODE = Told(Case.NOT_A_CODE, "This code isn’t an ApduStudio pairing code: scan the one “Pair a phone...” shows in ApduStudio’s Phones dialog.")
        val NEWER = Told(Case.NEWER, "This pairing code comes from a newer ApduStudio: update ApduStudio for Android.")
        val NOT_LOCAL = Told(Case.NOT_LOCAL, "This code gives an address outside the local network, and ApduStudio never makes such a code: scan the one “Pair a phone...” shows in ApduStudio’s Phones dialog.")
        val LOCAL_NETWORK = Told(Case.LOCAL_NETWORK, "Without local network access, this phone can’t reach your PC.")
        val NO_PAIRING = Told(Case.NO_PAIRING, "This pairing code was used already, or expired: “Pair a phone...” shows a new one in ApduStudio’s Phones dialog. If you didn’t pair another phone with it, forget that phone there.")
        val WRONG_CODE = Told(Case.WRONG_CODE, "This isn’t the code ApduStudio shows now: scan the code on its screen.")
        val REFUSED = Told(Case.REFUSED, "The person at the PC refused to pair this phone.")
        val NO_ANSWER = Told(Case.NO_ANSWER, "Nobody answered in ApduStudio’s window within two minutes: scan a new code to ask again.")
        val PAIRING_STOPPED = Told(Case.PAIRING_STOPPED, "Another device tried to pair at the same time: pairing stopped. Start again.")
        val UNFINISHED = Told(Case.UNFINISHED, "The pairing didn’t finish: scan a new code in ApduStudio.")

        /** The Android Keystore failed to make or give the phone's key (§3.4). */
        val NO_KEY = Told(Case.NO_KEY, "This phone couldn’t make its key for the link: Android’s keystore failed. Try again; if it fails again, restart the phone.")

        /** Something this app didn't foresee failed: the link stopped rather than the app. */
        fun fault(e: Throwable) = Told(Case.FAULT, "Something in this app failed (for a bug report: ${e.javaClass.simpleName}), and the link stopped: link again. If it happens again, restart the app.")

        /** `bye` `forgotten` on a link (§4.4). */
        fun forgotBy(pc: String) = Told(Case.FORGOTTEN, "$pc forgot this phone: pair again to use it.")

        /** `access_denied` or `not_paired` at the next link (§4.4). */
        fun noLongerKnows(pc: String) = Told(Case.FORGOTTEN, "$pc no longer knows this phone: pair again.")

        fun update(choice: Versions.Choice.Update, phone: List<Int>, pc: List<Int>) = if (choice.end == End.PHONE) {
            Told(Case.UPDATE_APP, "This phone’s app speaks version ${phone.max()} of the link; ApduStudio needs ${pc.max()}: update ApduStudio for Android.")
        } else {
            Told(Case.UPDATE_PC, "This phone’s app needs version ${phone.max()} of the link; ApduStudio speaks ${pc.max()}: update ApduStudio on the PC.")
        }

        /** The PC of a code presented another key: it was sent nothing (§3.4). */
        fun otherKeyPairing(address: String) = Told(
            Case.OTHER_KEY,
            "The PC at $address isn’t the one whose code you scanned: this phone sent it nothing. Scan the code on ApduStudio’s screen again.",
        )

        /** A paired PC presented another key (§4.3). */
        fun otherKey(pc: String) = Told(
            Case.OTHER_KEY,
            "$pc doesn’t prove it is the PC this phone paired with. If “New identity...” was chosen in its Phones dialog, or ApduStudio reinstalled, pair again.",
        )

        fun unreachablePairing(addresses: List<String>) = Told(
            Case.UNREACHABLE,
            "This phone can’t reach the PC at ${addresses.joinToString(" or ")}: is the phone on the PC’s network, with “Pair a phone...” open in ApduStudio’s Phones dialog?",
        )

        fun unreachable(pc: String) = Told(
            Case.UNREACHABLE,
            "This phone can’t reach $pc: is it on the same network, with “Listen for the paired phones” on in ApduStudio’s Phones dialog? If the PC’s address changed, scan a new code there.",
        )

        /** The PC sent something this app doesn't read (§10.3). */
        fun protocol(pc: String) = Told(Case.PROTOCOL, "The link to $pc ended: it sent something this app doesn’t read.")

        /** The PC's `error` `protocol`: it didn't read what this app sent. */
        fun protocolFromPc(pc: String) = Told(Case.PROTOCOL, "$pc ended the link: it couldn’t read what this app sent.")

        fun ended(pc: String) = Told(Case.ENDED, "The link to $pc ended.")

        /**
         * The link failed while the app was out of view. Some Android versions cut the network of
         * an app that leaves the screen, or whose screen goes off (§11.2), but a PC that slept or
         * left the network gives the same: the cause is only likely. Not a failure: the phone
         * links again on coming back, and keeps the exchanges.
         */
        fun away(pc: String) = Told(
            Case.AWAY,
            "The link to $pc ended while this app was off the screen (some Android versions cut an app’s network then).",
        )

        /** `bye` `closing`: the PC stopped listening, or ApduStudio ended (§3.1, §11.3). */
        fun closedBy(pc: String) = Told(
            Case.CLOSED,
            "$pc closed the link: “Listen for the paired phones” was turned off in ApduStudio’s Phones dialog, or ApduStudio ended. This phone keeps trying, and links again once it listens.",
        )

        /** A command came while another was in flight: this phone ended the link (§10.3). */
        val CROSSED = Told(Case.PROTOCOL, "ApduStudio sent a command while another was in flight: the link ended.")

        /** The link ended during a command (§10.3, §11.2). */
        val UNANSWERED = Told(Case.UNANSWERED, "Whether the card received the last command isn’t known.")
    }
}

/** Android's local network permission (§3.1), or a fake. */
interface LocalNetwork {
    /** Whether the app may reach the local network; when it may not and [ask], asks the person first. */
    suspend fun allowed(ask: Boolean): Boolean
}

/** What the phone says of itself on the link (§6.1). */
class PhoneSelf(model: String, val app: String, val versions: List<Int> = Versions.SPOKEN, val limits: () -> Limits? = { null }) {
    /** The model as Android gives it, cut to 40 code points; "Android" if it gives none. */
    val device: String = LinkText.own(model, 40).ifBlank { "Android" }
}

/** Where pairing stands, for the screen. */
enum class PairStep {
    /** Asking Android's local network permission (§3.1). */
    LOCAL_NETWORK,
    CONNECTING,

    /** `pair` sent: ApduStudio asks the person at the PC. */
    WAITING,
}

/** The link's phase, for the screen. */
sealed interface LinkPhase {
    data object Idle : LinkPhase

    /** Pairing with the PC of a code; [comparison], the value to compare with its window (§3.4). */
    data class Pairing(val comparison: String, val step: PairStep) : LinkPhase

    data class Linking(val pc: KeptPc) : LinkPhase

    data class Linked(val pc: KeptPc) : LinkPhase
}

/**
 * The phone's end of the link: pairing (§4), linking to a paired PC and again when a link ends
 * (§11.3), forgetting (§4.4). One thing at a time: scanning a code, linking or stopping ends what
 * went before. [scope] must run on one thread, [reader]'s; the connections' blocking work runs
 * elsewhere.
 */
class PhoneLink(
    private val scope: CoroutineScope,
    private val transport: Transport,
    private val store: PcStore,
    private val self: PhoneSelf,
    private val localNetwork: LocalNetwork,
    private val reader: LinkReader,
    /** Milliseconds for deadlines, never set back. */
    private val monotonic: () -> Long,
    /** Milliseconds since 1970, for when a PC was paired and last linked. */
    private val wallClock: () -> Long,
) {
    private val _phase = MutableStateFlow<LinkPhase>(LinkPhase.Idle)
    val phase: StateFlow<LinkPhase> = _phase.asStateFlow()

    private val _told = MutableStateFlow<Told?>(null)

    /** What the phone told the person last, until the person acts again. */
    val told: StateFlow<Told?> = _told.asStateFlow()

    private val _log = MutableStateFlow(LinkLog())

    /** The commands of the link up, or of the last one, for the faceplate (§9.5). */
    val log: StateFlow<LinkLog> = _log.asStateFlow()

    private val _pcs = MutableStateFlow(store.all())

    /** The PCs kept, the one linked or paired with last first. */
    val pcs: StateFlow<List<KeptPc>> = _pcs.asStateFlow()

    /** The comparison value of the code scanned last (§3.4). */
    var comparison: String? = null
        private set

    private var job: Job? = null
    private var session: LinkSession? = null

    /** What ends what goes on now, from Stop, Forget or another start until the start's job runs. */
    private class Ending(val bye: ByeReason)

    @Volatile
    private var ending: Ending? = null

    /** The code scanned last, until its pairing takes it. */
    private var scanned: PairingCode? = null

    /** The request of the last link, which may outlive it: the next link waits for its end (§11.2). */
    private var running: Job? = null

    /** The person scanned a QR code whose text is [text] (§4.1). */
    fun scan(text: String) {
        when (val read = PairingCode.read(text)) {
            is PairingCode.Read.Ok -> {
                scanned = read.code
                start(ByeReason.STOPPED) { pairScanned() }
            }
            else -> _told.value = unread(read)
        }
    }

    /** What [text], scanned, tells when it isn't a code this app pairs with; null when it is one. */
    fun unread(text: String): Told? = PairingCode.read(text).let { if (it is PairingCode.Read.Ok) null else unread(it) }

    private fun unread(read: PairingCode.Read): Told = when (read) {
        is PairingCode.Read.Ok, PairingCode.Read.NotACode -> Told.NOT_A_CODE
        PairingCode.Read.Newer -> Told.NEWER
        PairingCode.Read.NotLocal -> Told.NOT_LOCAL
    }

    /** Links to [pc], by default the one linked or paired with last. */
    fun link(pc: KeptPc? = store.all().firstOrNull()) {
        if (pc != null) start(ByeReason.STOPPED) { linkTo(pc) }
    }

    /**
     * Something unforeseen failed in the link's work (the scope's exception handler calls this):
     * the link stops and says so, rather than Android ending the app.
     */
    fun failed(e: Throwable) {
        start(ByeReason.STOPPED) { finish(Told.fault(e)) }
    }

    /** The person saw what was told: it goes. */
    fun dismiss() {
        _told.value = null
    }

    /** Stop: ends the link, or the pairing, at once (§11.2). */
    fun stop() = start(ByeReason.STOPPED) {}

    /** Forget: the PC is no longer kept, and a link to it ends with `bye` `forgotten` (§4.4). */
    fun forget(fingerprint: Bytes) {
        store.forget(fingerprint)
        _pcs.value = store.all()
        val phase = _phase.value
        val current = (phase as? LinkPhase.Linked)?.pc ?: (phase as? LinkPhase.Linking)?.pc
        if (current?.fingerprint == fingerprint) {
            start(ByeReason.FORGOTTEN) {}
        } else if (current == null) {
            // No link runs: nothing is kept of one (§11.2).
            _log.value = _log.value.cleared()
        }
    }

    /** Ends what went before, telling a linked PC [bye], then does [work]. */
    private fun start(bye: ByeReason, work: suspend () -> Unit) {
        val previous = job
        val mine = Ending(bye).also { ending = it }
        _told.value = null
        job = scope.launch {
            // A link says its last words itself (§11.2); anything else just stops.
            session?.let { live ->
                live.end(bye)
                withTimeoutOrNull(2 * BYE_MS) { previous?.join() }
            }
            previous?.cancelAndJoin()
            if (ending === mine) ending = null
            // A command a dropped link left running is the person's to end too (§9.4).
            if (running?.isActive == true) reader.cancel()
            // What ended told nothing: the person ended it. The exchanges go with it: Stop, Forget,
            // a pairing, a link the person asks for (§11.2).
            _phase.value = LinkPhase.Idle
            _told.value = null
            _log.value = _log.value.cleared()
            work()
        }
    }

    /** No link follows: the exchanges go too (§11.2), whatever ended it. */
    private fun finish(told: Told?) {
        _phase.value = LinkPhase.Idle
        _told.value = told
        _log.value = _log.value.cleared()
    }

    private fun keep(pc: KeptPc) {
        store.keep(pc)
        _pcs.value = store.all()
    }

    /** The PC no longer knows this phone: it is forgotten here too, and no link follows (§4.4). */
    private fun forgotten(pc: KeptPc, told: Told): Try {
        store.forget(pc.fingerprint)
        _pcs.value = store.all()
        return Try.Over(told)
    }

    /**
     * Pairs with the PC of the code scanned last, then links. The code, its token and the `pair`
     * that carries it end with [pair]'s frame, before the link: none stays for the whole link.
     */
    private suspend fun pairScanned() {
        val code = scanned?.also { scanned = null } ?: return
        // A command a link left running ends first (§11.2).
        running?.join()
        val paired = pair(code) ?: return
        keepLinked(session(paired.connection, paired.pc))
    }

    /** A connection the pairing ended with: the link to [pc] starts on it. */
    private class NewLink(val connection: Connection, val pc: KeptPc)

    /**
     * §4.2: the comparison value first, then `pair`, sent again for 130 s if the connection ends.
     * The new link, or null once the person was told why there is none.
     */
    private suspend fun pair(code: PairingCode): NewLink? {
        fun over(told: Told): NewLink? {
            finish(told)
            return null
        }
        val mine = try {
            transport.fingerprint()
        } catch (e: LinkFailure.NoKey) {
            return over(Told.NO_KEY)
        }
        val value = Fingerprints.comparison(code.token, code.fingerprint, mine)
        comparison = value
        _phase.value = LinkPhase.Pairing(value, PairStep.LOCAL_NETWORK)
        if (!localNetwork.allowed(ask = true)) return over(Told.LOCAL_NETWORK)
        _phase.value = LinkPhase.Pairing(value, PairStep.CONNECTING)
        // The same pair each time; the token goes only to the PC that proved the code's key.
        val pair = PairMessage(self.versions, self.app, self.device, self.limits(), code.token)
        var first: Long? = null
        var pause = FIRST_PAUSE_MS
        while (true) {
            val connection = try {
                transport.connect(code.addresses, code.port, code.fingerprint)
            } catch (e: LinkFailure.OtherKey) {
                return over(Told.otherKeyPairing(e.address))
            } catch (e: LinkFailure.NoKey) {
                return over(Told.NO_KEY)
            } catch (e: LinkFailure) {
                if (first == null) return over(Told.unreachablePairing(code.addresses))
                null
            }
            if (connection != null) {
                try {
                    connection.send(pair)
                    val since = first ?: monotonic().also { first = it }
                    _phase.value = LinkPhase.Pairing(value, PairStep.WAITING)
                    val answer = asking(connection) { withTimeoutOrNull(since + PAIR_WAIT_MS - monotonic()) { connection.receive() } }
                    when (answer) {
                        null -> {
                            connection.close()
                            return over(Told.UNFINISHED)
                        }
                        is Paired -> {
                            if (answer.info.version !in self.versions) {
                                protocolError(connection, "The PC chose a version this phone didn’t list.")
                                return over(Told.protocol("The PC"))
                            }
                            val pc = KeptPc(code.fingerprint, answer.info.pc, answer.info.port, code.addresses, wallClock(), null)
                                .told(answer.info, connection.address, wallClock())
                            keep(pc)
                            if (endedAsItStarts(connection)) return null
                            return NewLink(connection, pc)
                        }
                        is ErrorMessage -> {
                            connection.close()
                            return over(pairingError(answer))
                        }
                        else -> {
                            protocolError(connection, "A message of type ${answer.type} while pairing.")
                            return over(Told.protocol("The PC"))
                        }
                    }
                } catch (e: LinkFailure.Refused) {
                    connection.close()
                    refusedWhilePairing(code)
                    return null
                } catch (e: LinkFailure) {
                    connection.close()
                    if (first == null) first = monotonic()
                } catch (e: ProtocolException) {
                    protocolError(connection, e.message ?: "")
                    return over(Told.protocol("The PC"))
                }
            }
            // The connection ended before paired or error: the same pair again, within 130 s.
            if (monotonic() + pause >= first!! + PAIR_WAIT_MS) return over(Told.UNFINISHED)
            _phase.value = LinkPhase.Pairing(value, PairStep.CONNECTING)
            delay(pause)
            pause = (pause * 2).coerceAtMost(MAX_PAUSE_MS)
        }
    }

    /**
     * The PC refused the phone in the handshake while pairing: no pairing is open there (§4.2).
     * A PC the phone kept no longer knows it (§3.4).
     */
    private fun refusedWhilePairing(code: PairingCode) {
        store.find(code.fingerprint)?.let { store.forget(it.fingerprint) }
        _pcs.value = store.all()
        finish(Told.NO_PAIRING)
    }

    private fun pairingError(error: ErrorMessage): Told = when (error.code) {
        ErrorCode.VERSION -> versionError(error)
        ErrorCode.NO_PAIRING -> Told.NO_PAIRING
        ErrorCode.WRONG_CODE -> Told.WRONG_CODE
        ErrorCode.PAIRING_STOPPED -> Told.PAIRING_STOPPED
        ErrorCode.REFUSED -> Told.REFUSED
        ErrorCode.NO_ANSWER -> Told.NO_ANSWER
        ErrorCode.PROTOCOL -> Told.protocolFromPc("The PC")
        ErrorCode.NOT_PAIRED, ErrorCode.NO_RESPONSE -> Told.ended("the PC")
    }

    private fun versionError(error: ErrorMessage): Told {
        val pc = error.versions.orEmpty()
        return when (val choice = Versions.choose(self.versions, pc.ifEmpty { listOf(1) })) {
            is Versions.Choice.Update -> Told.update(choice, self.versions, pc.ifEmpty { listOf(1) })
            // The PC says no version is common, though one is: it reads this app wrongly.
            is Versions.Choice.Chosen -> Told.protocolFromPc("The PC")
        }
    }

    /** How a try at linking ended: for good, or to be tried again (§11.3). */
    private sealed interface Try {
        /** No link again by itself; [told], if anything, for the person. */
        data class Over(val told: Told?) : Try

        /**
         * Linking again to [pc] after [pauseMs]; after a failed try, null: twice the last pause.
         * [told]: what the person should know of the link that ended, shown while linking again (§10.3).
         */
        data class Again(val pc: KeptPc, val pauseMs: Long?, val told: Told? = null) : Try
    }

    private suspend fun linkTo(pc: KeptPc) {
        // A command a link left running ends first (§11.2).
        running?.join()
        keepLinked(linkOnce(pc))
    }

    /**
     * Links again while the app is on the screen, when a link ends otherwise than by a Stop, a
     * Forget or a refusal (§11.3): 1 s after it ended, or 5 s after `bye` `closing`, then twice
     * as long after each failed try, up to 30 s; never before the request the link left has
     * ended (§11.2). A first try that fails is a failed try like the others: a PC not reached,
     * or an alert in the handshake, which isn't the PC's (§3.4).
     */
    private suspend fun keepLinked(first: Try) {
        var tried = first
        var pause = 0L
        while (true) {
            when (val last = tried) {
                is Try.Over -> return finish(last.told)
                is Try.Again -> {
                    pause = last.pauseMs ?: (pause * 2).coerceIn(FIRST_PAUSE_MS, MAX_PAUSE_MS)
                    // A notice that doesn't block: the phone links again meanwhile. What ended the last
                    // link stays until the next one ends; a failed try tells only when nothing else is,
                    // or in place of AWAY, whose cause is only likely: a PC not reached says more.
                    if (last.pauseMs != null) {
                        _told.value = last.told
                    } else if (_told.value == null || _told.value?.case == Told.Case.AWAY) {
                        _told.value = last.told
                    }
                    _phase.value = LinkPhase.Linking(last.pc)
                    delay(pause)
                    reader.foreground.first { it }
                    running?.join()
                    tried = linkOnce(last.pc)
                }
            }
        }
    }

    /**
     * Links to a paired PC: `hello`, then the link (§5.3). A try that fails, the first included,
     * is tried again with what it told ([Try.Again]), unless the PC refused the phone, forgot it,
     * speaks no version in common or isn't the one paired ([Try.Over]).
     */
    private suspend fun linkOnce(pc: KeptPc): Try {
        fun failed(told: Told) = Try.Again(pc, null, told)
        _phase.value = LinkPhase.Linking(pc)
        if (!localNetwork.allowed(ask = false)) return Try.Over(Told.LOCAL_NETWORK)
        val connection = try {
            transport.connect(pc.addresses, pc.port, pc.fingerprint)
        } catch (e: LinkFailure.OtherKey) {
            return Try.Over(Told.otherKey(pc.shown))
        } catch (e: LinkFailure.NoKey) {
            return Try.Over(Told.NO_KEY)
        } catch (e: LinkFailure) {
            return failed(Told.unreachable(pc.shown))
        }
        try {
            connection.send(PhoneHello(self.versions, self.app, self.device, self.limits()))
            return when (val answer = withTimeoutOrNull(LinkSession.SILENCE_MS) { connection.receive() }) {
                null -> {
                    withTimeoutOrNull(BYE_MS) { runCatching { connection.send(Bye(ByeReason.SILENT)) } }
                    connection.close()
                    failed(Told.ended(pc.shown))
                }
                is PcHello -> {
                    if (answer.info.version !in self.versions) {
                        protocolError(connection, "The PC chose a version this phone didn’t list.")
                        return Try.Over(Told.protocol(pc.shown))
                    }
                    // Ended as it starts: a PC forgotten meanwhile isn't kept again.
                    if (endedAsItStarts(connection)) return Try.Over(null)
                    val kept = pc.told(answer.info, connection.address, wallClock())
                    keep(kept)
                    session(connection, kept)
                }
                is ErrorMessage -> {
                    connection.close()
                    when (answer.code) {
                        ErrorCode.NOT_PAIRED -> forgotten(pc, Told.noLongerKnows(pc.shown))
                        ErrorCode.VERSION -> Try.Over(versionError(answer))
                        ErrorCode.PROTOCOL -> failed(Told.protocolFromPc(pc.shown))
                        else -> failed(Told.ended(pc.shown))
                    }
                }
                is Bye -> {
                    connection.close()
                    if (answer.reason == ByeReason.FORGOTTEN) forgotten(pc, Told.forgotBy(pc.shown)) else failed(Told.ended(pc.shown))
                }
                else -> {
                    protocolError(connection, "A message of type ${answer.type} before hello.")
                    failed(Told.protocol(pc.shown))
                }
            }
        } catch (e: LinkFailure.Refused) {
            connection.close()
            return forgotten(pc, Told.noLongerKnows(pc.shown))
        } catch (e: LinkFailure) {
            connection.close()
            return failed(Told.ended(pc.shown))
        } catch (e: ProtocolException) {
            protocolError(connection, e.message ?: "")
            return failed(Told.protocol(pc.shown))
        }
    }

    /**
     * [wait]s for the PC's answer to `pair`, while its window asks the person. Stopped meanwhile
     * (Stop, Forget, another pairing), the phone says `bye`, so that the PC withdraws its
     * question (§4.2), and closes.
     */
    private suspend fun <T> asking(connection: Connection, wait: suspend () -> T): T = try {
        wait()
    } catch (e: CancellationException) {
        ending?.let { end ->
            withContext(NonCancellable) {
                withTimeoutOrNull(BYE_MS) { runCatching { connection.send(Bye(end.bye)) } }
                connection.close()
            }
        }
        throw e
    }

    /**
     * Whether the person ended the link just as it started, the PC's `hello` or `paired` read
     * and the phone's `reader` not sent yet: the phone then says `bye`, which may come before
     * `reader` (§5.3), and closes.
     */
    private suspend fun endedAsItStarts(connection: Connection): Boolean {
        val bye = ending?.bye ?: return false
        withTimeoutOrNull(BYE_MS) { runCatching { connection.send(Bye(bye)) } }
        connection.close()
        return true
    }

    /** The link, once `paired` or `hello` came (§5.3), until it ends; how it ended. */
    private suspend fun session(connection: Connection, pc: KeptPc): Try {
        // An automatic link to the same PC keeps the exchanges (§11.2): start() cleared them otherwise.
        _log.value = _log.value.next(monotonic())
        val link = LinkSession(connection, reader, scope, monotonic, _log)
        session = link
        _phase.value = LinkPhase.Linked(pc)
        // Linked again after Android cut the network: said once, for a while or until this link's
        // first command, then the live display, which shows that command.
        _told.value?.takeIf { it.case == Told.Case.AWAY }?.let { away ->
            val current = _log.value.link
            scope.launch {
                withTimeoutOrNull(AWAY_SHOWN_MS) { _log.first { log -> log.exchanges.any { it.link == current } } }
                if (_told.value === away) _told.value = null
            }
        }
        val end = try {
            link.run()
        } finally {
            if (session === link) session = null
            running = link.running
            // The exchanges stay for the next link to the same PC; a command left without its answer goes.
            _log.value = _log.value.ended()
        }
        // §10.3: a command whose outcome isn't known is told; a plain drop shows LINKING alone.
        val unknown = Told.UNANSWERED.takeIf { link.commandUnanswered }
        return when (end) {
            is LinkSession.End.Bye -> when (end.reason) {
                ByeReason.FORGOTTEN -> forgotten(pc, Told.forgotBy(pc.shown))
                // What the person must hear first: a command left without its answer, else that the PC closed.
                ByeReason.CLOSING -> Try.Again(pc, CLOSING_PAUSE_MS, unknown ?: Told.closedBy(pc.shown))
                else -> Try.Again(pc, FIRST_PAUSE_MS, unknown)
            }
            is LinkSession.End.Error -> when (end.error.code) {
                ErrorCode.NOT_PAIRED -> forgotten(pc, Told.noLongerKnows(pc.shown))
                ErrorCode.VERSION -> Try.Over(versionError(end.error))
                ErrorCode.PROTOCOL -> Try.Again(pc, FIRST_PAUSE_MS, Told.protocolFromPc(pc.shown))
                // The PC gave up on a request (§9.3): it knows, and the phone links again from a clean state.
                ErrorCode.NO_RESPONSE -> Try.Again(pc, FIRST_PAUSE_MS)
                else -> Try.Again(pc, FIRST_PAUSE_MS, unknown)
            }
            is LinkSession.End.Protocol -> Try.Again(pc, FIRST_PAUSE_MS, if (end.crossed) Told.CROSSED else Told.protocol(pc.shown))
            // Out of view, a link that fails is most likely Android's doing: the person is told why on coming back.
            is LinkSession.End.Failed, LinkSession.End.Silent ->
                Try.Again(pc, FIRST_PAUSE_MS, unknown ?: Told.away(pc.shown).takeIf { !reader.foreground.value })
            // Stop or Forget: what the person does next follows.
            is LinkSession.End.Ended -> Try.Over(null)
        }
    }

    /** A line that isn't a message of the PC: `error` `protocol`, then the connection closes (§5.3). */
    private suspend fun protocolError(connection: Connection, why: String) {
        withTimeoutOrNull(BYE_MS) { runCatching { connection.send(ErrorMessage(ErrorCode.PROTOCOL, why)) } }
        connection.close()
    }

    private companion object {
        /** How long the phone waits for `paired` or `error` from its first `pair` (§4.2). */
        const val PAIR_WAIT_MS = 130_000L

        /** The pause before connecting again, doubled after each failure up to the most (§11.3). */
        const val FIRST_PAUSE_MS = 1_000L
        const val MAX_PAUSE_MS = 30_000L

        /** After `bye` `closing`, the PC's listener went off: the first pause is longer (§11.3). */
        const val CLOSING_PAUSE_MS = 5_000L

        /** How long "linked again" is shown after Android cut the network (§11.2). */
        const val AWAY_SHOWN_MS = 8_000L

        /** At most this long to send a last `bye` or `error` on a connection that ends. */
        const val BYE_MS = 1_000L
    }
}
