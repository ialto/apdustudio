// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.nfc


/*
 * The contract of the ports, which [CardEngine] relies on:
 *
 * - Each suspending call ends as soon as its caller is cancelled, without waiting for the NFC
 *   service: [CardEngine] keeps its deadlines (§9.3) by cancelling, and a call that never
 *   returns must not hold the engine. A blocking call runs on a thread of its own, its result
 *   awaited (`AndroidNfc` through `NfcCalls`); `withContext` won't do, as it waits for the
 *   thread.
 * - The port classifies Android's exceptions itself, as [NfcException]: `TagLostException`
 *   TAG_LOST, another `IOException` IO, `SecurityException` STALE, `IllegalStateException`
 *   NOT_CONNECTED (§9.3).
 * - `onCard` reaches the engine's thread, the one its scope runs on.
 * - `close()` returns at once, from any thread.
 */

/**
 * A card reader mode found: its [facts], as Android's technologies describe it (phone-link.md
 * §6.1, `card`), and the ports to reach it. The calls to the NFC service suspend, so that
 * [CardEngine] keeps its own deadlines (§9.3) and the tests a clock of their own; the Android
 * side runs them off the interface's thread. Version 2's channels (`NfcA`, `NfcB`, `NfcF`,
 * `NfcV`, `MifareUltralight`, `MifareClassic`) come beside [isoDep], on the same [tag].
 */
class FoundCard(
    val facts: CardFacts,
    val tag: TagPort,
    /** Its ISO-DEP, for a card of type A or B that offers it; null for any other. */
    val isoDep: IsoDepPort?,
)

/** What every card found offers. */
interface TagPort {
    /** Whether the card is still in the field (`TagTechnology.isConnected()`); throws [NfcException]. */
    suspend fun isPresent(): Boolean

    /** Ends the card's connection, if any; from any thread, at once. */
    fun close()
}

/** A card's ISO-DEP (ISO/IEC 14443-4), through Android's `IsoDep`. */
interface IsoDepPort {
    /** `IsoDep.connect()`; throws [NfcException]. */
    suspend fun connect()

    /** `IsoDep.getMaxTransceiveLength()`, once connected. */
    val maxTransceiveLength: Int

    /** `IsoDep.isExtendedLengthApduSupported()`, once connected. */
    val extended: Boolean

    /** `IsoDep.getTimeout()` at the first connection, before the app set one: Android's default, for the screen. */
    val defaultTimeoutMs: Int

    /** `IsoDep.setTimeout` with [nfcTimeoutMs], then `transceive`; throws [NfcException]. */
    suspend fun transceive(apdu: ByteArray, nfcTimeoutMs: Int): ByteArray

    /** `IsoDep.close()`, from any thread, at once: a `transceive` waiting on it ends (§9.4). */
    fun close()
}

/** A call to the NFC service that failed, by the exception Android threw. */
class NfcException(val failure: NfcFailure, message: String? = null) : Exception(message)

/** Android's reader mode. */
interface NfcReaderPort {
    val power: NfcPower

    /**
     * Turns reader mode on: [onCard] for each card it finds, called on the engine's thread;
     * throws [NfcException].
     */
    suspend fun enable(onCard: (FoundCard) -> Unit)

    /** Turns reader mode off; throws [NfcException]. */
    suspend fun disable()
}
