// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import java.io.File
import java.io.IOException

/**
 * A PC this phone paired with, as it keeps it (phone-link.md §4.3): never a token. [name] is the
 * PC's own, as `paired` and `hello` give it; [addresses], the last that worked first.
 */
data class KeptPc(
    val fingerprint: Bytes,
    val name: String,
    val port: Int,
    val addresses: List<String>,
    val pairedMs: Long,
    val linkedMs: Long?,
) {
    /**
     * Its key as ApduStudio shows keys, "9F86 D081 884C 7D65": the fingerprint's first eight bytes
     * in groups of two. It tells apart two PCs of one name.
     */
    val key: String
        get() = fingerprint.toByteArray().take(8).chunked(2).joinToString(" ") { two -> two.joinToString("") { "%02X".format(it) } }

    /** The name to show: cleaned (§5.2), one mark at most on each character, and never empty. */
    val shown: String get() = LinkText.shown(name).ifEmpty { "The PC" }

    /** What it says of itself in [info], the addresses it gives on the local network first. */
    fun told(info: PcInfo, address: String, now: Long): KeptPc {
        val local = info.addresses.filter { PcAddress.isLocal(it) }.distinct()
        val ordered = if (address in local) listOf(address) + (local - address) else local
        return copy(name = info.pc, port = info.port, addresses = ordered.ifEmpty { addresses }, linkedMs = now)
    }
}

/** The PCs the phone keeps, the one it linked or paired with last first. */
interface PcStore {
    fun all(): List<KeptPc>

    /** Keeps [pc] in place of the one with its fingerprint, if any. */
    fun keep(pc: KeptPc)

    fun forget(fingerprint: Bytes)

    fun find(fingerprint: Bytes): KeptPc? = all().firstOrNull { it.fingerprint == fingerprint }
}

/** The PCs in memory, for the tests and the demo. */
class MemoryPcStore(pcs: List<KeptPc> = emptyList()) : PcStore {
    private val pcs = pcs.toMutableList()

    @Synchronized
    override fun all() = pcs.sortedByDescending { it.linkedMs ?: it.pairedMs }

    @Synchronized
    override fun keep(pc: KeptPc) {
        pcs.removeAll { it.fingerprint == pc.fingerprint }
        pcs += pc
    }

    @Synchronized
    override fun forget(fingerprint: Bytes) {
        pcs.removeAll { it.fingerprint == fingerprint }
    }
}

/**
 * The PCs in a file of the app's own storage, which no backup takes: JSON, written whole to a
 * file beside it, then renamed over it.
 */
class FilePcStore(private val file: File) : PcStore {
    private val memory = MemoryPcStore(read())

    override fun all() = memory.all()

    @Synchronized
    override fun keep(pc: KeptPc) {
        memory.keep(pc)
        write()
    }

    @Synchronized
    override fun forget(fingerprint: Bytes) {
        memory.forget(fingerprint)
        write()
    }

    private fun write() {
        val pcs = memory.all().map { pc ->
            JsonObject(
                linkedMapOf(
                    "fingerprint" to JsonString(pc.fingerprint.toString()),
                    "name" to JsonString(pc.name),
                    "port" to JsonNumber(pc.port.toString()),
                    "addresses" to JsonArray(pc.addresses.map(::JsonString)),
                    "paired" to JsonNumber(pc.pairedMs.toString()),
                ).also { fields -> pc.linkedMs?.let { fields["linked"] = JsonNumber(it.toString()) } },
            )
        }
        val next = File(file.path + ".new")
        next.writeText(Json.write(JsonObject(linkedMapOf("pcs" to JsonArray(pcs)))) + "\n", Charsets.UTF_8)
        if (!next.renameTo(file)) {
            file.delete()
            if (!next.renameTo(file)) throw IOException("The paired PCs couldn't be written.")
        }
    }

    /** The PCs kept; none if the file is missing or can't be read. */
    private fun read(): List<KeptPc> = try {
        val root = Json.parse(file.readText(Charsets.UTF_8).trimEnd('\n')) as JsonObject
        (root.fields["pcs"] as JsonArray).items.map { item ->
            val f = (item as JsonObject).fields
            fun text(name: String) = (f.getValue(name) as JsonString).value
            fun number(name: String) = (f.getValue(name) as JsonNumber).text.toLong()
            KeptPc(
                fingerprint = Bytes.parse(text("fingerprint"))!!,
                name = text("name"),
                port = number("port").toInt(),
                addresses = (f.getValue("addresses") as JsonArray).items.map { (it as JsonString).value },
                pairedMs = number("paired"),
                linkedMs = f["linked"]?.let { (it as JsonNumber).text.toLong() },
            )
        }
    } catch (e: Exception) {
        emptyList()
    }
}
