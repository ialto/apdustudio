// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.model

import com.ialto.apdustudio.link.Bytes
import com.ialto.apdustudio.link.Fingerprints
import com.ialto.apdustudio.link.KeptPc
import com.ialto.apdustudio.link.LinkLog
import com.ialto.apdustudio.link.LinkPhase
import com.ialto.apdustudio.link.LowLatency
import com.ialto.apdustudio.link.PairStep
import com.ialto.apdustudio.link.PhoneLink
import com.ialto.apdustudio.link.Told
import com.ialto.apdustudio.nfc.CardState
import com.ialto.apdustudio.nfc.PhoneInfo
import com.ialto.apdustudio.nfc.ReaderStatus
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.time.Instant
import java.time.ZoneId
import java.time.temporal.ChronoUnit

/**
 * The faceplate fed by the phone and its link: the card and the phone's limits from the NFC
 * side; pairing, linking, forgetting and the link's commands from [link].
 */
class LinkFeed(
    reader: StateFlow<ReaderStatus>,
    phone: PhoneInfo,
    private val link: PhoneLink,
    scope: CoroutineScope,
    private val clock: () -> Long,
    /** The phone's time and time zone: the days since a PC last linked, as a calendar counts them. */
    private val wallClock: () -> Long = System::currentTimeMillis,
    private val zone: () -> ZoneId = ZoneId::systemDefault,
    /** Wi-Fi's low latency, as the app asked it of Android (WifiLatency). */
    lowLatency: StateFlow<LowLatency> = MutableStateFlow(LowLatency.OFF),
) : ReaderFeed {
    /** What only the screen knows: pairing shown, a PC chosen to forget, the camera refused. */
    private data class Screen(val pairing: Boolean = false, val forgetting: String? = null, val notice: Notice? = null)

    private val screen = MutableStateFlow(Screen())

    /** What the link gives the faceplate; [log], linked. */
    private class Linked(val state: LinkState, val log: LinkLog?, val notice: Notice?)

    private val linked = combine(link.phase, link.told, link.pcs, link.log, screen) { phase, told, pcs, log, s ->
        // Linking with PCS shown, why the phone links again stays for LINKING's title.
        val shown = told.takeUnless { phase is LinkPhase.Linking && s.pairing }
        Linked(state(phase, pcs, s, log, told), log.takeIf { phase is LinkPhase.Linked }, s.notice ?: shown?.let(::notice))
    }

    override val model: StateFlow<ReaderModel> = combine(reader, linked, lowLatency) { r, l, w ->
        val traffic = l.log?.let { Traffic.of(it, toldCard = (r.card as? CardState.InPlace)?.number) } ?: Traffic()
        ReaderModel(r, phone, l.state, traffic.exchanges, traffic.running, traffic.fault, l.notice, w)
    }.stateIn(scope, SharingStarted.Eagerly, ReaderModel(reader.value, phone, lowLatency = lowLatency.value))

    init {
        // Once linked, pairing is over: when the link ends, the faceplate is back to no PC.
        scope.launch { link.phase.collect { if (it is LinkPhase.Linked) screen.update { s -> s.copy(pairing = false, forgetting = null) } } }
    }

    private fun state(phase: LinkPhase, pcs: List<KeptPc>, s: Screen, log: LinkLog, told: Told?): LinkState = when (phase) {
        is LinkPhase.Linked -> LinkState.Linked(phase.pc.shown, "WI-FI", log.rttMs?.coerceIn(0, Int.MAX_VALUE.toLong())?.toInt(), log.sinceMs)
        is LinkPhase.Linking -> if (s.pairing) {
            LinkState.Pairing(pcs.map(::paired), forgetting = pcs.map(::paired).firstOrNull { it.id == s.forgetting }, linking = phase.pc.shown)
        } else {
            linking(phase.pc.shown, told)
        }
        is LinkPhase.Pairing -> LinkState.Pairing(
            pcs.map(::paired),
            Fingerprints.groups(phase.comparison),
            when (phase.step) {
                PairStep.LOCAL_NETWORK -> PairStage.LOCAL_NETWORK
                PairStep.CONNECTING -> PairStage.CONNECTING
                PairStep.WAITING -> PairStage.WAITING
            },
        )
        LinkPhase.Idle -> if (s.pairing) {
            LinkState.Pairing(pcs.map(::paired), forgetting = pcs.map(::paired).firstOrNull { it.id == s.forgetting })
        } else {
            LinkState.None(pcs.firstOrNull()?.shown, lastLinked = pcs.firstOrNull()?.let { it.linkedMs != null } ?: true)
        }
    }

    private fun paired(pc: KeptPc) = PairedPc(pc.shown, pc.linkedMs?.let { daysAgo(it) }, pc.fingerprint.toString(), pc.key)

    /** Days from [thenMs] to today, on the phone's calendar: yesterday at 23:00 is a day ago at 8:00. */
    private fun daysAgo(thenMs: Long): Int {
        val zone = zone()
        fun day(ms: Long) = Instant.ofEpochMilli(ms).atZone(zone).toLocalDate()
        return ChronoUnit.DAYS.between(day(thenMs), day(wallClock())).coerceIn(0, Int.MAX_VALUE.toLong()).toInt()
    }

    override fun now(): Long = clock()

    override fun stop() = link.stop()

    override fun link() {
        screen.value = Screen()
        link.link()
    }

    override fun pair() {
        // PCS while linking shows the list, and the linking goes on: a code scanned stops it.
        dismissShown()
        screen.value = Screen(pairing = true)
    }

    /** What the person saw goes; linking, why the phone links again stays, for LINKING's title. */
    private fun dismissShown() {
        if (link.phase.value !is LinkPhase.Linking) link.dismiss()
    }

    override fun scan() = Unit

    override fun leavePairing(all: Boolean) {
        if (screen.value.forgetting != null && !all) {
            screen.update { it.copy(forgetting = null) }
            return
        }
        if (link.phase.value is LinkPhase.Pairing) link.stop()
        dismissShown()
        screen.value = Screen()
    }

    override fun scanned(text: String) {
        screen.update { it.copy(notice = null, forgetting = null) }
        // Linking, a scan that isn't a code is said on the list only: LINKING keeps its cause.
        if (link.phase.value is LinkPhase.Linking) {
            link.unread(text)?.let { told ->
                screen.update { it.copy(notice = notice(told)) }
                return
            }
        }
        link.scan(text)
    }

    override fun noCamera(refused: Boolean) {
        screen.update { it.copy(pairing = true, notice = if (refused) NO_CAMERA else CAMERA_FAILED) }
    }

    override fun askForget(id: String) {
        screen.update { it.copy(forgetting = id, notice = null) }
        dismissShown()
    }

    override fun forget() {
        val id = screen.value.forgetting ?: return
        screen.update { it.copy(forgetting = null) }
        Bytes.parse(id)?.let { link.forget(it) }
    }

    override fun resumed() {
        // Back from the app's settings: what was missing may be granted now.
        if (model.value.notice?.settings == true) {
            screen.update { it.copy(notice = null) }
            link.dismiss()
        }
    }

    companion object {
        val NO_CAMERA = Notice(
            "NO CAMERA ACCESS",
            "Without the camera, this phone can’t read the pairing code, and there is no code to type.",
            settings = true,
        )

        val CAMERA_FAILED = Notice(
            "CAMERA DIDN’T OPEN",
            "The camera didn’t open: another app may be using it. Close that app, then scan again.",
        )

        /**
         * The title of LINKING after [told]: that the phone tries again, but for a link that ended
         * during a command, whose card may or may not have received it (§10.3).
         */
        fun linkingTitle(told: Told): String = if (told.case == Told.Case.UNANSWERED) notice(told).title else TRYING_AGAIN

        const val TRYING_AGAIN = "TRYING AGAIN"

        /** LINKING to [pc], after [told] or with nothing to say of the last link. */
        fun linking(pc: String, told: Told?) = LinkState.Linking(pc, told?.text, told?.let(::linkingTitle), listen = told?.case in LISTEN)

        /** What ended a link that the PC's "Listen for the paired phones" can bring back. */
        private val LISTEN = setOf(Told.Case.UNREACHABLE, Told.Case.CLOSED)

        /** What the faceplate shows of what the link told. */
        fun notice(told: Told) = Notice(
            when (told.case) {
                Told.Case.NOT_A_CODE -> "NOT A PAIRING CODE"
                Told.Case.NEWER, Told.Case.UPDATE_APP -> "UPDATE THIS APP"
                Told.Case.UPDATE_PC -> "UPDATE APDUSTUDIO"
                Told.Case.NOT_LOCAL -> "NOT ON THE LOCAL NETWORK"
                Told.Case.LOCAL_NETWORK -> "NO LOCAL NETWORK ACCESS"
                Told.Case.NO_PAIRING -> "CODE USED OR EXPIRED"
                Told.Case.WRONG_CODE -> "NOT THE CODE SHOWN NOW"
                Told.Case.REFUSED -> "PAIRING REFUSED"
                Told.Case.NO_ANSWER -> "NOBODY ANSWERED"
                Told.Case.PAIRING_STOPPED -> "PAIRING STOPPED"
                Told.Case.FORGOTTEN -> "THE PC FORGOT THIS PHONE"
                Told.Case.CLOSED -> "THE PC CLOSED THE LINK"
                Told.Case.AWAY -> "LINKED AGAIN"
                Told.Case.OTHER_KEY -> "NOT THE PC EXPECTED"
                Told.Case.UNREACHABLE -> "PC NOT REACHED"
                Told.Case.UNFINISHED -> "PAIRING DIDN’T FINISH"
                Told.Case.PROTOCOL, Told.Case.ENDED -> "LINK ENDED"
                Told.Case.UNANSWERED -> "LINK ENDED DURING A COMMAND"
                Told.Case.NO_KEY -> "NO KEY FOR THE LINK"
                Told.Case.FAULT -> "THE LINK STOPPED"
            },
            // Shown once linked again (§11.2); LINKING shows the cause alone as it links.
            if (told.case == Told.Case.AWAY) told.text + " This phone linked again, and LOG keeps the exchanges." else told.text,
            settings = told.case == Told.Case.LOCAL_NETWORK,
            calm = told.case == Told.Case.AWAY,
        )
    }
}
