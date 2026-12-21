// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc

import android.app.Activity
import android.content.Context
import android.nfc.NfcAdapter
import android.nfc.Tag
import android.nfc.TagLostException
import android.nfc.tech.IsoDep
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
     * The card [tag] describes, from the tag alone (no call to the NFC service); null for a tag
     * of none of the four technologies. A card whose fields don't fit what §6.1 says of them is
     * reported all the same: the engine shows it, and announces it to no PC.
     */
    private fun found(tag: Tag): FoundCard? {
        val uid = tag.id ?: ByteArray(0)
        val isoDep = IsoDep.get(tag)
        val b = NfcB.get(tag)
        val a = NfcA.get(tag)
        val f = NfcF.get(tag)
        val v = NfcV.get(tag)
        val storage = StorageClass.entries.filter { it.androidName in tag.techList }.toSet()
        val facts = when {
            b != null -> CardFacts(
                Tech.B, uid, applicationData = b.applicationData, protocolInfo = b.protocolInfo,
                hiLayerResponse = isoDep?.hiLayerResponse, storage = storage,
            )
            a != null -> CardFacts(Tech.A, uid, atqa = a.atqa, sak = byteArrayOf(a.sak.toByte()), historical = isoDep?.historicalBytes, storage = storage)
            f != null -> CardFacts(Tech.F, uid, pmm = f.manufacturer, systemCode = f.systemCode, storage = storage)
            v != null -> CardFacts(Tech.V, uid, dsfid = byteArrayOf(v.dsfId), responseFlags = byteArrayOf(v.responseFlags), storage = storage)
            else -> return null
        }
        // A card that takes no APDUs is connected through its own technology, to ask whether it is there.
        val own: TagTechnology = b ?: a ?: f ?: v!!
        val port = AndroidTag(isoDep ?: own, isoDep)
        return FoundCard(facts, port, port.isoDep)
    }

    /**
     * One discovery of a card, whatever its technology. Every call goes through [call]: on
     * [NfcCalls]' thread, after a close in progress, Android's exceptions classified (§9.3).
     * Android connects one of a tag's technologies at a time; [presence] is the one that says
     * whether the card is there when none is connected. Version 1 has one channel, ISO-DEP's
     * APDUs ([IsoDepChannel]); version 2's, for the frames of `NfcA`, `NfcB`, `NfcF`, `NfcV`
     * and the memory of `MifareUltralight` and `MifareClassic`, come beside it, through [call]
     * too, each with its own time limit where the class has one.
     */
    private inner class AndroidTag(private val presence: TagTechnology, isoDep: IsoDep?) : TagPort {
        /** The technology connected, if any. */
        @Volatile
        private var connected: TagTechnology? = null

        /** The close in progress, which the tag's next call waits for. */
        @Volatile
        private var closing: Thread? = null

        val isoDep: IsoDepPort? = isoDep?.let { IsoDepChannel(it) }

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
