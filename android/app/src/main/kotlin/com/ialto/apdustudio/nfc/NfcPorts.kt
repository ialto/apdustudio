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
 * §6.1, `card`), and the port of the class that serves it (§8.2): [isoDep] for an ISO-DEP card,
 * [storage] for any other, one of the two. The calls to the NFC service suspend, so that
 * [CardEngine] keeps its own deadlines (§9.3) and the tests a clock of their own; the Android
 * side runs them off the interface's thread.
 */
class FoundCard(
    val facts: CardFacts,
    val tag: TagPort,
    /** Its ISO-DEP, for a card of type A or B that offers it; null for any other. */
    val isoDep: IsoDepPort?,
    /** The class that serves a storage card (`facts.served`); null for an ISO-DEP card. */
    val storage: StoragePort? = null,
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

/**
 * The class that serves a storage card (§8.2): `MifareClassic`, `MifareUltralight`, `NfcV`,
 * `NfcA`, `NfcB` or `NfcF`. [StorageCard] calls only what its class has. Each call takes
 * `limitMs`, the class's time limit to have in force for it: the port calls `setTimeout` first
 * when that isn't the limit in force; null for a class without one (`NfcB`, `NfcV`). Every
 * call throws [NfcException] as [IsoDepPort.transceive] does.
 */
interface StoragePort {
    /** The class's `connect()`, then what it allows: [maxTransceiveLength] and [ownTimeoutMs]. */
    suspend fun connect()

    /** The class's `getMaxTransceiveLength()`, once connected: `max_frame` (§6.1). */
    val maxTransceiveLength: Int

    /** The class's `getTimeout()` at the first connection, before the app set one; null for a class without. */
    val ownTimeoutMs: Int?

    /** `transceive` of `NfcA`, `NfcB`, `NfcF`, `NfcV` or `MifareUltralight`: the frame without its CRC (§8.7). */
    suspend fun transceive(frame: ByteArray, limitMs: Int?): ByteArray

    /** `MifareUltralight.readPages`: 4 pages from [page] on, 16 bytes. */
    suspend fun readPages(page: Int, limitMs: Int?): ByteArray

    /** `MifareUltralight.writePage`: 4 bytes. */
    suspend fun writePage(page: Int, data: ByteArray, limitMs: Int?)

    /** `MifareClassic.authenticateSectorWithKeyA` or, [keyB], `B`: whether Android says yes. */
    suspend fun authenticate(sector: Int, keyB: Boolean, key: ByteArray, limitMs: Int?): Boolean

    /** `MifareClassic.readBlock`: 16 bytes. */
    suspend fun readBlock(block: Int, limitMs: Int?): ByteArray

    /** `MifareClassic.writeBlock`: 16 bytes. */
    suspend fun writeBlock(block: Int, data: ByteArray, limitMs: Int?)

    /** The class's `close()`, from any thread, at once: a call waiting on it ends (§9.4). */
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
