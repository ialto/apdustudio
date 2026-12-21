// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

/** Text as the link counts, cuts and cleans it (phone-link.md §5.2). */
object LinkText {
    /** A text's length in Unicode code points: a character outside the BMP counts 1. */
    fun length(text: String): Int = text.codePointCount(0, text.length)

    /** The first [max] code points of [text], never cut inside a character. */
    fun cut(text: String, max: Int): String =
        if (length(text) <= max) text else text.substring(0, text.offsetByCodePoints(0, max))

    /** Characters that show nothing but can carry data, removed with the categories below. */
    private fun hidden(cp: Int): Boolean =
        cp in 0xFE00..0xFE0F || cp in 0xE0100..0xE01EF || cp in 0x180B..0x180F ||
            cp == 0x034F || cp == 0x115F || cp == 0x1160 || cp == 0x3164 || cp == 0xFFA0

    /**
     * Text from the other end made fit for a person, a log or the screen: format characters,
     * unassigned and private-use characters, surrogates and [hidden] ones removed, then each run
     * of controls, line and paragraph separators and spaces made one space between two
     * characters kept, and nothing at either end.
     */
    fun clean(text: String): String {
        val out = StringBuilder(text.length)
        var space = false
        var i = 0
        while (i < text.length) {
            val cp = text.codePointAt(i)
            i += Character.charCount(cp)
            when (Character.getType(cp).toByte()) {
                Character.FORMAT, Character.UNASSIGNED, Character.PRIVATE_USE, Character.SURROGATE -> continue
                Character.CONTROL, Character.LINE_SEPARATOR, Character.PARAGRAPH_SEPARATOR, Character.SPACE_SEPARATOR -> {
                    space = out.isNotEmpty()
                    continue
                }
            }
            if (hidden(cp)) continue
            if (space) out.append(' ')
            space = false
            out.appendCodePoint(cp)
        }
        return out.toString()
    }

    /**
     * The combining diacritical marks, which stack over the character before them: Unicode's
     * blocks of them. A script's own marks, a Devanagari vowel sign for one, follow its rules.
     */
    private fun diacritic(cp: Int): Boolean =
        cp in 0x0300..0x036F || cp in 0x1AB0..0x1AFF || cp in 0x1DC0..0x1DFF || cp in 0x20D0..0x20FF || cp in 0xFE20..0xFE2F

    /**
     * Text from the other end for the screen: [clean], then one combining diacritical mark at
     * most on each character, and none with no character under it, so that marks stacked by
     * the dozen can't draw over the faceplate. ApduStudio keeps a phone's name so too.
     */
    fun shown(text: String): String {
        val cleaned = clean(text)
        val out = StringBuilder(cleaned.length)
        // At the start, and after a space, there is no character to carry a mark.
        var marked = true
        var space = false
        var i = 0
        while (i < cleaned.length) {
            val cp = cleaned.codePointAt(i)
            i += Character.charCount(cp)
            if (cp == ' '.code) {
                // A space before anything is written would lead the name.
                space = out.isNotEmpty()
                continue
            }
            if (diacritic(cp)) {
                if (marked || space) continue
                marked = true
            } else {
                marked = false
            }
            if (space) out.append(' ')
            space = false
            out.appendCodePoint(cp)
        }
        return out.toString()
    }

    /** A text of the phone's own for the link: no lone surrogate, and [max] code points at most. */
    fun own(text: String, max: Int): String {
        val out = StringBuilder(text.length)
        var i = 0
        while (i < text.length) {
            val c = text[i]
            if (Character.isHighSurrogate(c) && i + 1 < text.length && Character.isLowSurrogate(text[i + 1])) {
                out.append(c).append(text[i + 1])
                i += 2
            } else {
                out.append(if (Character.isSurrogate(c)) '\uFFFD' else c)
                i++
            }
        }
        return cut(out.toString(), max)
    }
}
