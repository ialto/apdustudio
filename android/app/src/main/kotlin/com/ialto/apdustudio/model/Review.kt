// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.model

/**
 * Past exchanges held for reading (LOG): what the link kept when LOG opened, oldest first, so
 * that new ones don't move the list under a finger, and the one read, by its place in it. In
 * memory only, never in the saved state: it goes with the link.
 */
class Review(
    val held: List<Exchange>,
    val open: Int? = null,
    /** The one read last, by its place: the list comes back to it. */
    val last: Int? = null,
) {
    fun opened(): Exchange? = open?.let { held.getOrNull(it) }

    /** The exchange [by] places newer (1) or older (-1) than the one read; the same at an end. */
    fun step(by: Int): Review {
        val now = open ?: return this
        val next = now + by
        return if (next in held.indices) Review(held, next, last) else this
    }

    /** Back to the held list. */
    fun close(): Review = Review(held, last = open ?: last)

    /** The exchange [key] read, among these held; the list alone if it isn't there. */
    fun opening(key: ExchangeKey): Review = Review(held, held.indexOfFirst { it.key == key }.takeIf { it >= 0 })
}
