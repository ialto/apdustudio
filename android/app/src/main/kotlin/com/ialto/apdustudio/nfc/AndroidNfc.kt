// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import android.app.Activity
import android.content.Context
import android.nfc.NfcAdapter
import android.nfc.Tag
import android.nfc.TagLostException
import android.nfc.tech.IsoDep
import android.nfc.tech.MifareClassic
import android.nfc.tech.MifareUltralight
import android.nfc.tech.NfcA
import android.nfc.tech.NfcB
import android.nfc.tech.NfcF
import android.nfc.tech.NfcV
import android.nfc.tech.TagTechnology
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import com.ialto.apdustudio.link.StorageClass
import com.ialto.apdustudio.link.Tech
import java.io.IOException
import java.lang.ref.WeakReference

/**
 * Android's NFC for [CardEngine]: reader mode in the activity on the screen, and the cards it
 * finds, as their tags' technologies describe them (phone-link.md §6.1, §8.2).
 *
 * Every call that reaches the NFC service goes through [NfcCalls], off the interface's thread;
 * the engine keeps each call's deadline. Closing, which ends a `transceive` waiting (§9.4), runs
 * at once on a thread of its own, and the tag's next call waits for it.
 */
/**
 * [presenceDelayMs]: how often Android itself checks that a card is there, in reader mode; null,
 * as Android sets it. Only a debug build sets it ([Tuning]).
 */
class AndroidNfc(context: Context, private val presenceDelayMs: Int? = null) : NfcReaderPort {
    private val adapter: NfcAdapter? = NfcAdapter.getDefaultAdapter(context)
    private val main = Handler(Looper.getMainLooper())

    /** The activity on the screen, which reader mode belongs to: it sets itself as it resumes. */
    @Volatile
    var activity: Activity? = null

    /** The activity reader mode went on in, to turn it off there. */
    private var enabledIn: WeakReference<Activity>? = null

    private val calls = NfcCalls()

    override val power: NfcPower
        get() = when {
            adapter == null -> NfcPower.ABSENT
            adapter.isEnabled -> NfcPower.ON
            else -> NfcPower.OFF
        }

    override suspend fun enable(onCard: (FoundCard) -> Unit) {
        val nfc = adapter ?: throw NfcException(NfcFailure.IO, "This phone has no NFC.")
        val activity = activity ?: throw NfcException(NfcFailure.IO, "The app isn't on the screen.")
        calls.run {
            guard {
                nfc.enableReaderMode(
                    activity,
                    // On one of Android's threads: the card goes to the engine's, the interface's.
                    { tag -> found(tag)?.let { card -> main.post { onCard(card) } } },
                    FLAGS,
                    options(presenceDelayMs),
                )
            }
        }
        enabledIn = WeakReference(activity)
    }

    override suspend fun disable() {
        val nfc = adapter ?: return
        val activity = enabledIn?.get() ?: return
        enabledIn = null
        calls.run { guard { nfc.disableReaderMode(activity) } }
    }

    /**
     * The card [tag] describes, from the tag alone (no call to the NFC service), and the class
     * that serves it, the first of `IsoDep`, `MifareClassic`, `MifareUltralight`, `NfcV`, `NfcA`,
     * `NfcB`, `NfcF` that its tag offers (§8.2); null for a tag of none of the four technologies.
     * A card whose fields don't fit what §6.1 says of them is reported all the same: the engine
     * shows it, and announces it to no PC.
     */
    private fun found(tag: Tag): FoundCard? {
        val uid = tag.id ?: ByteArray(0)
        val b = NfcB.get(tag)
        val a = NfcA.get(tag)
        val f = NfcF.get(tag)
        val v = NfcV.get(tag)
        val isoDep = IsoDep.get(tag)?.takeIf { a != null || b != null }
        // Android's classification of a type A card's memory, from its SAK and ATQA: no call either.
        val classic = if (isoDep == null) MifareClassic.get(tag) else null
        val ultralight = if (isoDep == null && classic == null) MifareUltralight.get(tag) else null
        val (served, technology) = when {
            isoDep != null -> Served.ISO_DEP to isoDep
            classic != null -> Served.MIFARE_CLASSIC to classic
            ultralight != null -> Served.MIFARE_ULTRALIGHT to ultralight
            v != null -> Served.NFC_V to v
            a != null -> Served.NFC_A to a
            b != null -> Served.NFC_B to b
            f != null -> Served.NFC_F to f
            else -> return null
        }
        val storage = StorageClass.entries.filter { it.androidName in tag.techList }.toSet()
        val classicFacts = classic?.let { ClassicFacts(classicType(it.type), it.size, it.blockCount) }
        val ultralightType = ultralight?.let { ultralightType(it.type) }
        val facts = when {
            b != null -> CardFacts(
                Tech.B, uid, applicationData = b.applicationData, protocolInfo = b.protocolInfo,
                hiLayerResponse = isoDep?.hiLayerResponse, storage = storage, served = served,
            )
            a != null -> CardFacts(
                Tech.A, uid, atqa = a.atqa, sak = byteArrayOf(a.sak.toByte()), historical = isoDep?.historicalBytes, storage = storage,
                served = served, classic = classicFacts, ultralight = ultralightType,
            )
            f != null -> CardFacts(Tech.F, uid, pmm = f.manufacturer, systemCode = f.systemCode, storage = storage, served = served)
            else -> CardFacts(Tech.V, uid, dsfid = byteArrayOf(v!!.dsfId), responseFlags = byteArrayOf(v.responseFlags), storage = storage, served = served)
        }
        val port = AndroidTag(technology, isoDep, technology.takeIf { served.storage })
        return FoundCard(facts, port, port.isoDep, port.storage)
    }

    private fun classicType(type: Int) = when (type) {
        MifareClassic.TYPE_CLASSIC -> ClassicType.CLASSIC
        MifareClassic.TYPE_PLUS -> ClassicType.PLUS
        MifareClassic.TYPE_PRO -> ClassicType.PRO
        else -> ClassicType.UNKNOWN
    }

    private fun ultralightType(type: Int) = when (type) {
        MifareUltralight.TYPE_ULTRALIGHT -> UltralightType.ULTRALIGHT
        MifareUltralight.TYPE_ULTRALIGHT_C -> UltralightType.ULTRALIGHT_C
        else -> UltralightType.UNKNOWN
    }

    /**
     * One discovery of a card, served by one of Android's classes, [presence], the only one the
     * phone connects to for the card's stay (§8.2), whose `isConnected()` says whether the card
     * is there. Every call goes through [call]: on [NfcCalls]' thread, after a close in progress,
     * Android's exceptions classified (§9.3). An ISO-DEP card's APDUs go through [isoDep], a
     * storage card's calls through [storage], with the time limit its class has, if it has one.
     */
    private inner class AndroidTag(private val presence: TagTechnology, isoDep: IsoDep?, storage: TagTechnology?) : TagPort {
        /** The technology connected, if any. */
        @Volatile
        private var connected: TagTechnology? = null

        /** The close in progress, which the tag's next call waits for. */
        @Volatile
        private var closing: Thread? = null

        val isoDep: IsoDepPort? = isoDep?.let { IsoDepChannel(it) }

        val storage: StoragePort? = storage?.let { StorageChannel(it) }

        /** [work] on the NFC service's side; [technology] connected first, unless it is already. */
        suspend fun <T> call(technology: TagTechnology?, work: () -> T): T = calls.run {
            settled()
            guard {
                if (technology != null && connected !== technology) {
                    connected?.let { other ->
                        connected = null
                        other.close()
                    }
                    technology.connect()
                    connected = technology
                }
                work()
            }
        }

        override suspend fun isPresent(): Boolean {
            val technology = connected ?: presence
            return call(technology) { technology.isConnected }
        }

        override fun close() {
            val technology = connected ?: return
            connected = null
            closing = Thread({
                try {
                    technology.close()
                } catch (e: IOException) {
                    // A card gone closes so: nothing more to say.
                } catch (e: RuntimeException) {
                    // The same, for a tag out of date.
                }
            }, "nfc-close").apply {
                isDaemon = true
                start()
            }
        }

        /** Waits for the close in progress, if any: a call never overtakes it. */
        private fun settled() {
            closing?.join()
            closing = null
        }

        /** ISO-DEP's APDUs (ISO/IEC 14443-4), with the time limit `IsoDep` has. */
        private inner class IsoDepChannel(private val port: IsoDep) : IsoDepPort {
            @Volatile
            override var maxTransceiveLength = 0
                private set

            @Volatile
            override var extended = false
                private set

            @Volatile
            override var defaultTimeoutMs = 0
                private set

            private var timeoutRead = false

            override suspend fun connect() = call(port) {
                // Each of these asks the NFC service: here, off the interface's thread.
                maxTransceiveLength = port.maxTransceiveLength
                extended = port.isExtendedLengthApduSupported
                if (!timeoutRead) {
                    defaultTimeoutMs = port.timeout
                    timeoutRead = true
                }
            }

            // Not connected again by itself: a closed connection is the engine's to reopen (§9.4).
            override suspend fun transceive(apdu: ByteArray, nfcTimeoutMs: Int): ByteArray = call(null) {
                port.timeout = nfcTimeoutMs
                port.transceive(apdu)
            }

            override fun close() = this@AndroidTag.close()
        }

        /**
         * A storage card's class: `MifareClassic`, `MifareUltralight`, `NfcV`, `NfcA`, `NfcB` or
         * `NfcF`, each call Android's own, nothing sent to the card that the engine didn't ask.
         * The class's time limit is set only when it changes (§9.3); `NfcB` and `NfcV` have none.
         */
        private inner class StorageChannel(private val port: TagTechnology) : StoragePort {
            @Volatile
            override var maxTransceiveLength = 0
                private set

            @Volatile
            override var ownTimeoutMs: Int? = null
                private set

            private var timeoutRead = false

            /** The class's limit in force: a connection starts with Android's own, a close having reset it. */
            private var inForce: Int? = null

            override suspend fun connect() = call(port) {
                maxTransceiveLength = when (port) {
                    is MifareClassic -> port.maxTransceiveLength
                    is MifareUltralight -> port.maxTransceiveLength
                    is NfcA -> port.maxTransceiveLength
                    is NfcB -> port.maxTransceiveLength
                    is NfcF -> port.maxTransceiveLength
                    is NfcV -> port.maxTransceiveLength
                    else -> 0
                }
                val now = when (port) {
                    is MifareClassic -> port.timeout
                    is MifareUltralight -> port.timeout
                    is NfcA -> port.timeout
                    is NfcF -> port.timeout
                    else -> null
                }
                if (!timeoutRead) {
                    ownTimeoutMs = now
                    timeoutRead = true
                }
                inForce = now
            }

            /** `setTimeout`, before a call, when [limitMs] isn't the limit in force. */
            private fun limit(limitMs: Int?) {
                if (limitMs == null || limitMs == inForce) return
                when (port) {
                    is MifareClassic -> port.timeout = limitMs
                    is MifareUltralight -> port.timeout = limitMs
                    is NfcA -> port.timeout = limitMs
                    is NfcF -> port.timeout = limitMs
                    else -> return
                }
                inForce = limitMs
            }

            // Not connected again by itself: a closed connection is the engine's to reopen (§9.4).
            override suspend fun transceive(frame: ByteArray, limitMs: Int?): ByteArray = call(null) {
                limit(limitMs)
                when (port) {
                    is MifareUltralight -> port.transceive(frame)
                    is NfcA -> port.transceive(frame)
                    is NfcB -> port.transceive(frame)
                    is NfcF -> port.transceive(frame)
                    is NfcV -> port.transceive(frame)
                    else -> throw IllegalArgumentException("The engine sends no frame through ${port.javaClass.simpleName}.")
                }
            }

            override suspend fun readPages(page: Int, limitMs: Int?): ByteArray = call(null) {
                limit(limitMs)
                (port as MifareUltralight).readPages(page)
            }

            override suspend fun writePage(page: Int, data: ByteArray, limitMs: Int?) = call(null) {
                limit(limitMs)
                (port as MifareUltralight).writePage(page, data)
            }

            override suspend fun authenticate(sector: Int, keyB: Boolean, key: ByteArray, limitMs: Int?): Boolean = call(null) {
                limit(limitMs)
                val classic = port as MifareClassic
                if (keyB) classic.authenticateSectorWithKeyB(sector, key) else classic.authenticateSectorWithKeyA(sector, key)
            }

            override suspend fun readBlock(block: Int, limitMs: Int?): ByteArray = call(null) {
                limit(limitMs)
                (port as MifareClassic).readBlock(block)
            }

            override suspend fun writeBlock(block: Int, data: ByteArray, limitMs: Int?) = call(null) {
                limit(limitMs)
                (port as MifareClassic).writeBlock(block, data)
            }

            override fun close() = this@AndroidTag.close()
        }
    }

    /** Android's exceptions, as phone-link.md §9.3 classifies them. */
    private inline fun <T> guard(call: () -> T): T = try {
        call()
    } catch (e: TagLostException) {
        throw NfcException(NfcFailure.TAG_LOST, e.message)
    } catch (e: IOException) {
        throw NfcException(NfcFailure.IO, e.message)
    } catch (e: SecurityException) {
        // The tag is out of date: the card left and came back.
        throw NfcException(NfcFailure.STALE, e.message)
    } catch (e: IllegalStateException) {
        throw NfcException(NfcFailure.NOT_CONNECTED, e.message)
    } catch (e: RuntimeException) {
        throw NfcException(NfcFailure.IO, e.message)
    }

    companion object {
        /**
         * NFC-A, NFC-B, NFC-F and NFC-V, with no NDEF check, so that Android sends the card
         * nothing of its own (§8.2). The platform's sound at each card is off: the app's own is
         * quieter, and can be turned off.
         */
        /** Reader mode's options: Android's presence check every [presenceDelayMs] ms, if given. */
        fun options(presenceDelayMs: Int?) = Bundle().apply {
            presenceDelayMs?.let { putInt(NfcAdapter.EXTRA_READER_PRESENCE_CHECK_DELAY, it) }
        }

        const val FLAGS = NfcAdapter.FLAG_READER_NFC_A or NfcAdapter.FLAG_READER_NFC_B or
            NfcAdapter.FLAG_READER_NFC_F or NfcAdapter.FLAG_READER_NFC_V or
            NfcAdapter.FLAG_READER_SKIP_NDEF_CHECK or NfcAdapter.FLAG_READER_NO_PLATFORM_SOUNDS
    }
}
