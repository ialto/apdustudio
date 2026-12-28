// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemGestures
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.layout.findRootCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.ParagraphStyle
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextIndent
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.ialto.apdustudio.model.AntennaMark
import com.ialto.apdustudio.model.Badge
import com.ialto.apdustudio.model.BadgeStyle
import com.ialto.apdustudio.model.Content
import com.ialto.apdustudio.model.ExchangeKey
import com.ialto.apdustudio.model.ExchangePanel
import com.ialto.apdustudio.model.HexLines
import com.ialto.apdustudio.model.KeyValue
import com.ialto.apdustudio.model.PastPanel
import com.ialto.apdustudio.model.PastRow
import com.ialto.apdustudio.model.ScreenGeometry
import com.ialto.apdustudio.nfc.Antenna
import kotlinx.coroutines.flow.first
import kotlin.math.abs
import kotlin.math.roundToInt

/** The screen's geometry, to draw the card's mark over the antenna. */
val LocalScreen = staticCompositionLocalOf<ScreenGeometry?> { null }

/** The display's scroll, when the whole display scrolls its content (large fonts, rows). */
val LocalDisplayScroll = compositionLocalOf<ScrollState?> { null }

/** One character of the display's grid: Ubuntu Mono's advance, half an em, and the letter spacing. */
private const val CH_EM = 0.54f

/** The labels' small text. */
private val label: TextStyle @Composable @ReadOnlyComposable get() = Grid.small.copy(color = Glass.label)

/**
 * The width of [n] characters of the grid: one glyph's advance, scaled as Android scales the
 * text, times [n]. Converting [n] characters at once in sp wouldn't do: from a font scale of
 * 1.03, Android scales large sizes less than small ones.
 */
@Composable
internal fun ch(n: Float): Dp = with(LocalDensity.current) { Grid.small.fontSize.toDp() } * (CH_EM * n)

@Composable
private fun Line(text: String, style: TextStyle, modifier: Modifier = Modifier, maxLines: Int = Int.MAX_VALUE) {
    BasicText(text, modifier, style = style, maxLines = maxLines, overflow = TextOverflow.Ellipsis)
}

/**
 * What the display shows, set on its character grid; [onForget]: a PC's row was touched;
 * [onOpen]: a past exchange's row, by its key; [onStep]: to the newer (1) or older (-1).
 */
@Composable
fun DisplayContent(
    content: Content,
    plain: Boolean,
    onForget: (String) -> Unit = {},
    onOpen: (ExchangeKey) -> Unit = {},
    onStep: (Int) -> Unit = {},
) {
    when (content) {
        is Content.ExchangeView -> if (plain) PlainExchange(content.panel, onOpen) else ExchangeDisplay(content.panel, onOpen)
        is Content.Rows -> RowsDisplay(content, onForget)
        is Content.Message -> MessageDisplay(content, plain)
        is Content.Log -> LogDisplay(content, plain, onOpen)
        is Content.Past -> if (plain) PlainPast(content.panel, onStep) else PastDisplay(content.panel, onStep)
    }
}

/**
 * The exchange, and under it the exchanges before it that fit whole, at the display's foot. When
 * the exchange alone is taller than the display, the rows give way, its status word and meaning
 * come first, under its name, and it scrolls, rather than be cut.
 */
@Composable
private fun ExchangeDisplay(p: ExchangePanel, onOpen: (ExchangeKey) -> Unit) {
    val scroll = remember(p.counter, p.name) { ScrollState(0) }
    val measurer = rememberTextMeasurer()
    val indent = ch(2f)
    val small = Grid.small
    val glass = LocalPlate.current.glass
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val viewport = constraints.maxHeight
        SubcomposeLayout(
            Modifier.fadeUnder(scroll, gap = 4.dp, height = 14.dp).verticalScroll(scroll)
                .padding(end = if (scroll.maxValue > 0) 6.dp else 0.dp),
        ) { constraints ->
            val loose = constraints.copy(minHeight = 0, maxHeight = Constraints.Infinity)
            val top = subcompose("top") { HeadTop(p) }.single().measure(loose)
            // The bytes in their usual order, measured as text, not composed twice: the short order when they'd end below.
            fun tall(text: AnnotatedString?, width: Int, maxLines: Int = Int.MAX_VALUE) = if (text == null) 0 else
                measurer.measure(text, small, TextOverflow.Ellipsis, maxLines = maxLines, constraints = Constraints(maxWidth = width)).size.height
            val usual = top.height + tall(AnnotatedString(p.origin), loose.maxWidth, 2) + 10.dp.roundToPx() +
                tall(bytesText("> ", p.command, null, false, glass), loose.maxWidth, BYTE_LINES) +
                tall(bytesText("< ", p.answer, p.sw, p.error, glass), loose.maxWidth, BYTE_LINES) +
                tall(p.meaning.takeIf { it.isNotEmpty() }?.let(::AnnotatedString), loose.maxWidth - indent.roundToPx()) + 10.dp.roundToPx()
            val short = usual > viewport && p.sw.isNotEmpty()
            val body = subcompose("body") { HeadBody(p, short) }.single().measure(loose)
            val rule = subcompose("rule") { Box(Modifier.fillMaxWidth().height(1.dp).background(Glass.line)) }.single().measure(loose)
            // The latest first: the older ones give way first.
            var room = viewport - top.height - body.height - rule.height
            val rows = subcompose("rows") {
                for (row in p.previous) OpenRow(row, Glass.label, if (row.error) Glass.error else Glass.label, LIVE_ROW, onOpen)
            }.map { it.measure(loose) }.takeWhile { r -> (room >= r.height).also { if (it) room -= r.height } }
            val height = maxOf(viewport, top.height + body.height)
            layout(constraints.maxWidth, height) {
                top.place(0, 0)
                body.place(0, top.height)
                if (rows.isNotEmpty()) {
                    var y = height - rows.sumOf { it.height }
                    rule.place(0, y - rule.height)
                    for (r in rows) {
                        r.place(0, y)
                        y += r.height
                    }
                }
            }
        }
        ScrollBar(scroll)
    }
}

/** The exchange's readout and name; dimmed, all but the label, once its card is gone, as [HeadBody] is. */
@Composable
private fun HeadTop(p: ExchangePanel) {
    val stale = LocalPlate.current.glass.stale
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.padding(top = 10.dp).fillMaxWidth()) {
            Column(Modifier.weight(1f)) {
                Line(p.readout.label, label, maxLines = 1)
                Row(Modifier.height(54.dp).dim(p, stale), verticalAlignment = Alignment.Bottom) {
                    SevenSegments(
                        p.readout.digits,
                        Modifier.padding(bottom = 3.dp).semantics { contentDescription = p.readout.description },
                    )
                    Spacer(Modifier.width(4.dp))
                    Line(p.readout.unit, Grid.small.copy(lineHeight = 13.sp), Modifier.padding(bottom = 3.dp))
                }
            }
            Spacer(Modifier.width(ch(2f)))
            Column(horizontalAlignment = Alignment.End) {
                Line("EXCHANGE", label)
                Box(Modifier.height(54.dp).dim(p, stale), contentAlignment = Alignment.BottomEnd) {
                    Line(p.counter, Grid.large.copy(fontWeight = FontWeight.Normal, lineHeight = 19.sp), Modifier.padding(bottom = 4.dp))
                }
            }
        }
        Column(Modifier.dim(p, stale)) {
            p.deadlineBar?.let { DeadlineBar(it) }
            NameRow(p.name, p.badge)
        }
    }
}

/**
 * The exchange's origin, bytes, status word and what that means. [short]: the status word and its
 * meaning first, under the name, for a display too short for all.
 */
@Composable
private fun HeadBody(p: ExchangePanel, short: Boolean) {
    Column(Modifier.fillMaxWidth().dim(p, LocalPlate.current.glass.stale)) {
        if (short) {
            Outcome(p)
            Line(p.origin, label, maxLines = 2)
            Spacer(Modifier.height(10.dp))
            Bytes("> ", p.command, null, false)
            Bytes("< ", p.answer, null, p.error)
        } else {
            Line(p.origin, label, maxLines = 2)
            Spacer(Modifier.height(10.dp))
            Bytes("> ", p.command, null, false)
            Bytes("< ", p.answer, p.sw, p.error)
            if (p.meaning.isNotEmpty()) {
                Line(p.meaning, Grid.small.copy(color = if (p.error) Glass.error else Glass.text), Modifier.padding(start = ch(2f)))
            }
        }
        Spacer(Modifier.height(10.dp))
    }
}

/**
 * Dimmed to [stale] once the card is gone, as one picture: a badge's words stay darker than its
 * fill. The offscreen layer is kept from the start, so that the first frame after the card leaves
 * isn't blank.
 */
private fun Modifier.dim(p: ExchangePanel, stale: Float) = graphicsLayer {
    compositingStrategy = CompositingStrategy.Offscreen
    alpha = if (p.stale) stale else 1f
}

/** The status word and its meaning on one line, in the bytes' column: what the card said, first. */
@Composable
private fun Outcome(p: ExchangePanel) {
    val color = if (p.error) Glass.error else Glass.text
    val text = buildAnnotatedString {
        withStyle(SpanStyle(fontWeight = FontWeight.Bold, color = color)) { append(p.sw) }
        if (p.meaning.isNotEmpty()) withStyle(SpanStyle(color = color)) { append("  " + p.meaning) }
    }
    BasicText(text, Modifier.padding(start = ch(2f)), style = Grid.small)
}

/**
 * A command's name and its badge, which says what the command does: a long name wraps beside it,
 * balanced, as a message's title does; a word of it too long to fit there puts the badge under
 * the name, rather than be cut.
 */
@Composable
private fun NameRow(name: String, badge: Badge?) {
    val space = ch(1f)
    Layout(
        content = {
            Line(name, Grid.large.copy(lineHeight = 30.sp, lineBreak = LineBreak.Heading), maxLines = 2)
            badge?.let { BadgeChip(it) }
        },
        modifier = Modifier.padding(top = 6.dp).heightIn(min = 40.dp),
    ) { measurables, constraints ->
        val loose = constraints.copy(minWidth = 0, minHeight = 0)
        val chip = measurables.getOrNull(1)?.measure(loose)
        val beside = constraints.maxWidth - (chip?.let { it.width + space.roundToPx() } ?: 0)
        val under = chip != null && measurables[0].minIntrinsicWidth(Constraints.Infinity) > beside
        val text = measurables[0].measure(loose.copy(maxWidth = if (under || chip == null) constraints.maxWidth else maxOf(0, beside)))
        val chipHeight = chip?.height ?: 0
        val width = when {
            chip == null -> text.width
            under -> maxOf(text.width, chip.width)
            else -> text.width + constraints.maxWidth - beside
        }
        val height = maxOf(constraints.minHeight, if (under) text.height + chipHeight else maxOf(text.height, chipHeight))
        layout(maxOf(width, constraints.minWidth), height) {
            if (chip != null && under) {
                text.place(0, 0)
                chip.place(0, text.height)
            } else {
                text.place(0, (height - text.height) / 2)
                chip?.place(width - chip.width, (height - chipHeight) / 2)
            }
        }
    }
}

/** A row under LIVE: lower than a key, as the rows touch each other and nothing else is near. */
private val LIVE_ROW = 36.dp

/**
 * A past exchange in a list: its number, name, status word and time, and a mark that it opens;
 * touching it opens it. [marked]: the one read last.
 */
@Composable
private fun OpenRow(row: PastRow, color: Color, swColor: Color, height: Dp, onOpen: (ExchangeKey) -> Unit, marked: Boolean = false) {
    val style = Grid.small.copy(color = color)
    Row(
        Modifier.fillMaxWidth().height(height).rule(Glass.line)
            .then(if (marked) Modifier.background(Glass.line) else Modifier)
            .opens(row, onOpen),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(ch(1f)),
    ) {
        Line(row.number?.toString() ?: "", style, Modifier.width(ch(5f)), maxLines = 1)
        Line(row.name, Grid.small.copy(color = if (color == Glass.label) Glass.label else Glass.text), Modifier.weight(1f), maxLines = 1)
        Line(row.sw, style.copy(color = swColor), Modifier.width(ch(6f)), maxLines = 1)
        Line(row.time, style.copy(textAlign = TextAlign.End), Modifier.width(ch(8.5f)), maxLines = 1)
        Line("›", Grid.small.copy(color = Glass.label), Modifier.width(ch(1.5f)), maxLines = 1)
    }
}

/** Touching opens the row's exchange; TalkBack reads the row as one, and says what touching does. */
private fun Modifier.opens(row: PastRow, onOpen: (ExchangeKey) -> Unit): Modifier {
    val id = row.key ?: return this.clearAndSetSemantics { contentDescription = row.spoken }
    return this.clickable(role = Role.Button, onClickLabel = "Read all of it") { onOpen(id) }
        .clearAndSetSemantics {
            contentDescription = row.spoken
            role = Role.Button
            onClick("Read all of it") {
                onOpen(id)
                true
            }
        }
}

/** The rows of a list, with large fonts: two lines each, at least a key's height. */
@Composable
private fun PlainRow(row: PastRow, onOpen: (ExchangeKey) -> Unit, marked: Boolean = false) {
    val style = Grid.small.copy(lineHeight = 1.3.em)
    Column(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).rule(Glass.line)
            .then(if (marked) Modifier.background(Glass.line) else Modifier)
            .opens(row, onOpen)
            .padding(vertical = 4.dp),
        verticalArrangement = Arrangement.Center,
    ) {
        Line("#${row.number ?: ""}  ${row.name}  ›", style)
        Line("${row.sw} · ${row.time}", style.copy(color = if (row.error) Glass.error else Glass.label))
    }
}

/** LOG: the exchanges held when it opened, newest first; the list scrolls and holds still. */
@Composable
private fun LogDisplay(c: Content.Log, plain: Boolean, onOpen: (ExchangeKey) -> Unit) {
    val note = TextStyle(fontFamily = Fonts.ubuntu, fontSize = 13.sp, lineHeight = 19.sp, color = Glass.label)
    if (plain) {
        Column(Modifier.fillMaxWidth().padding(top = 10.dp)) {
            Line(c.title, label.copy(lineHeight = 1.3.em))
            c.rows.forEachIndexed { k, row -> PlainRow(row, onOpen, marked = k == c.focus) }
            BasicText(c.note, Modifier.padding(top = 10.dp), style = note)
        }
        return
    }
    val scroll = rememberScrollState()
    val rowPx = with(LocalDensity.current) { LOG_ROW.roundToPx() }
    LaunchedEffect(c.focus) {
        val focus = c.focus ?: return@LaunchedEffect
        snapshotFlow { scroll.maxValue }.first { it > 0 }
        scroll.scrollTo(((focus - 2) * rowPx).coerceAtLeast(0))
    }
    Column(Modifier.fillMaxSize()) {
        Spacer(Modifier.height(10.dp))
        Line(c.title, label)
        if (c.rows.isNotEmpty()) {
            Spacer(Modifier.height(4.dp))
            val head = Grid.small.copy(color = Glass.label)
            // The list's end padding, so that each label stands over its column, clear of the scrollbar.
            Row(
                Modifier.fillMaxWidth().padding(end = 10.dp).rule(Glass.lineStrong).clearAndSetSemantics { },
                horizontalArrangement = Arrangement.spacedBy(ch(1f)),
            ) {
                Line("#", head, Modifier.width(ch(5f)), maxLines = 1)
                Line("COMMAND", head, Modifier.weight(1f), maxLines = 1)
                Line("SW", head, Modifier.width(ch(6f)), maxLines = 1)
                Line("TIME", head.copy(textAlign = TextAlign.End), Modifier.width(ch(8.5f)), maxLines = 1)
                Line("", head, Modifier.width(ch(1.5f)), maxLines = 1)
            }
        }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            // Scrolled, the rows fade in under the header rather than be cut flush.
            Column(Modifier.fillMaxSize().fadeUnder(scroll, gap = 0.dp, height = 14.dp).verticalScroll(scroll).padding(end = 10.dp)) {
                c.rows.forEachIndexed { k, row ->
                    OpenRow(row, Glass.text, if (row.error) Glass.error else Glass.text, LOG_ROW, onOpen, marked = k == c.focus)
                }
                BasicText(c.note, Modifier.padding(top = 10.dp, bottom = 4.dp), style = note)
            }
            ScrollBar(scroll)
        }
    }
}

/** A row of LOG: a key's height. */
private val LOG_ROW = 48.dp

/** Where a scrolled list stands, at the display's right edge; nothing when it doesn't scroll. */
@Composable
fun BoxScope.ScrollBar(s: ScrollState) {
    if (s.maxValue <= 0 || s.maxValue == Int.MAX_VALUE) return
    val track = Glass.line
    val thumb = Glass.text
    Box(
        Modifier.align(Alignment.CenterEnd).fillMaxHeight().width(3.dp).drawBehind {
            val content = size.height + s.maxValue
            val h = (size.height * size.height / content).coerceAtLeast(12.dp.toPx())
            val top = (size.height - h) * s.value / s.maxValue
            drawRoundRect(track, cornerRadius = CornerRadius(2.dp.toPx()))
            drawRoundRect(thumb, topLeft = Offset(0f, top), size = Size(size.width, h), cornerRadius = CornerRadius(2.dp.toPx()))
        },
    )
}

/** Bytes in lines of as many as the width holds, each with its offset when there are several. */
@Composable
private fun HexBlock(arrow: String, hex: String, sw: String, error: Boolean, chars: Int, style: TextStyle = Grid.small, offsets: Boolean = false) {
    val bytes = byteList(hex)
    // On one line while it holds, else in lines with offsets, as the other block when it has them.
    val lines = if (offsets) {
        HexLines.of(bytes, HexLines.perLine(chars, bytes.size), sw, offsets = true)
    } else {
        HexLines.of(bytes, maxOf(1, bytes.size + 2), sw)
    }
    if (lines.isEmpty()) {
        Line(arrow, label)
        return
    }
    val text = buildAnnotatedString {
        lines.forEachIndexed { k, line ->
            if (k > 0) append('\n')
            withStyle(SpanStyle(color = Glass.label)) { append(if (k == 0) arrow else " ".repeat(arrow.length)) }
            // An offset is no data: dimmer, and set apart by a colon.
            if (line.offset != null) withStyle(SpanStyle(color = Glass.faint)) { append(if (line.offset.isBlank()) line.offset + "  " else line.offset + ": ") }
            append(line.bytes)
            line.sw?.let {
                if (line.bytes.isNotEmpty()) append(' ')
                withStyle(SpanStyle(fontWeight = FontWeight.Bold, color = if (error) Glass.error else Glass.text)) { append(it) }
            }
        }
    }
    BasicText(text, style = style)
}

private fun byteList(hex: String) = if (hex.isEmpty()) emptyList() else hex.split(' ')

/** Whether either block of an exchange needs offsets, at [chars]: then both have them, their bytes in one column. */
private fun offsets(p: PastPanel, chars: Int) =
    !HexLines.fits(chars, byteList(p.command).size) || !HexLines.fits(chars, byteList(p.answer).size, p.sw.isNotEmpty())

/** How many characters of the grid a width holds. */
@Composable
private fun charsIn(width: Dp): Int = (width / ch(1f)).toInt()

/** A key on the display's glass, to step to the older or the newer exchange. */
@Composable
private fun StepKey(text: String, older: Boolean, enabled: Boolean, modifier: Modifier, onStep: (Int) -> Unit) {
    Row(
        modifier.heightIn(min = 48.dp).alpha(if (enabled) 1f else 0.3f)
            .clip(RoundedCornerShape(8.dp))
            .border(1.dp, Glass.text.copy(alpha = 0.6f), RoundedCornerShape(8.dp))
            .clickable(enabled = enabled, role = Role.Button) { onStep(if (older) -1 else 1) }
            .semantics { contentDescription = if (older) "Older exchange" else "Newer exchange" },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
    ) {
        if (older) PathIcon(listOf("M15 5l-7 7l7 7"), Glass.text, size = 16.dp)
        Spacer(Modifier.width(4.dp))
        Line(text, Grid.small.copy(letterSpacing = 0.12.em), maxLines = 1)
        Spacer(Modifier.width(4.dp))
        if (!older) PathIcon(listOf("M9 5l7 7l-7 7"), Glass.text, size = 16.dp)
    }
}

/**
 * A horizontal swipe steps, as the keys do: to the left, the newer; to the right, the older. Only
 * from away from the screen's edges, where Android's back gesture starts.
 */
@Composable
private fun Modifier.swipes(onStep: (Int) -> Unit): Modifier {
    val density = LocalDensity.current
    val direction = LocalLayoutDirection.current
    val gestures = WindowInsets.systemGestures
    val margin = with(density) { 16.dp.toPx() }
    val far = with(density) { 56.dp.toPx() }
    var left by remember { mutableFloatStateOf(0f) }
    var width by remember { mutableFloatStateOf(0f) }
    // The faceplate is drawn again often (a new exchange, the trace's tick): the drag in flight
    // goes on with the latest action, rather than restarting with each.
    val step by rememberUpdatedState(onStep)
    return this
        .onGloballyPositioned {
            left = it.positionInWindow().x
            width = it.findRootCoordinates().size.width.toFloat()
        }
        .pointerInput(Unit) {
            var total = 0f
            var away = false
            detectHorizontalDragGestures(
                onDragStart = { start ->
                    val x = left + start.x
                    away = x > gestures.getLeft(density, direction) + margin && x < width - gestures.getRight(density, direction) - margin
                    total = 0f
                },
                onDragEnd = { if (away && abs(total) > far) step(if (total < 0) 1 else -1) },
            ) { change, dx ->
                if (away) {
                    total += dx
                    change.consume()
                }
            }
        }
}

/** A past exchange in full: the bytes scroll when long; the keys and a swipe step through the held ones. */
/**
 * An exchange read again: its readout, name, sizes and bytes, which scroll together when the
 * display is short of room, and under them the keys that step through the log.
 */
@Composable
private fun PastDisplay(p: PastPanel, onStep: (Int) -> Unit) {
    Column(Modifier.fillMaxSize().swipes(onStep)) {
        val scroll = remember(p.counter, p.position) { ScrollState(0) }
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            val chars = charsIn(maxWidth - 10.dp)
            Column(Modifier.fillMaxSize().fadeUnder(scroll, gap = 4.dp, height = 14.dp).verticalScroll(scroll).padding(end = 10.dp)) {
                Row(Modifier.padding(top = 10.dp).fillMaxWidth()) {
                    Column(Modifier.weight(1f)) {
                        Line(p.readout.label, label, maxLines = 1)
                        Row(Modifier.height(54.dp), verticalAlignment = Alignment.Bottom) {
                            SevenSegments(
                                p.readout.digits,
                                Modifier.padding(bottom = 3.dp).semantics { contentDescription = p.readout.description },
                            )
                            Spacer(Modifier.width(4.dp))
                            Line(p.readout.unit, Grid.small.copy(lineHeight = 13.sp), Modifier.padding(bottom = 3.dp))
                        }
                    }
                    Spacer(Modifier.width(ch(2f)))
                    Column(horizontalAlignment = Alignment.End) {
                        Line("EXCHANGE", label)
                        Box(Modifier.height(54.dp), contentAlignment = Alignment.BottomEnd) {
                            Line(p.counter, Grid.large.copy(fontWeight = FontWeight.Normal, lineHeight = 19.sp), Modifier.padding(bottom = 4.dp))
                        }
                    }
                }
                NameRow(p.name, p.badge)
                Line(p.origin, label, maxLines = 2)
                // The sizes first, then the bytes they count.
                KeyValueLine(KeyValue("BYTES", p.sizes))
                Spacer(Modifier.height(8.dp))
                val offsets = offsets(p, chars)
                HexBlock("> ", p.command, "", false, chars, offsets = offsets)
                HexBlock("< ", p.answer, p.sw, p.error, chars, offsets = offsets)
                if (p.meaning.isNotEmpty()) {
                    Line(p.meaning, Grid.small.copy(color = if (p.error) Glass.error else Glass.text), Modifier.padding(start = ch(2f)))
                }
                Spacer(Modifier.height(8.dp))
            }
            ScrollBar(scroll)
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(Glass.line))
        Spacer(Modifier.height(8.dp))
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            StepKey("OLDER", true, p.older, Modifier.weight(1f), onStep)
            Line(
                p.position,
                label.copy(textAlign = TextAlign.Center),
                Modifier.weight(1f).semantics { contentDescription = p.positionSpoken },
                maxLines = 1,
            )
            StepKey("NEWER", false, p.newer, Modifier.weight(1f), onStep)
        }
    }
}

/** A past exchange with large fonts: a plain list of its values, the keys below. */
@Composable
private fun PlainPast(p: PastPanel, onStep: (Int) -> Unit) {
    val small = Grid.small.copy(lineHeight = 1.3.em)
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val chars = charsIn(maxWidth)
        Column(Modifier.fillMaxWidth().swipes(onStep).padding(top = 10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            for ((k, v) in listOf(
                p.readout.label to "${p.readout.digits} ${p.readout.unit}",
                "EXCHANGE" to p.counter,
                "COMMAND" to (p.name + (p.badge?.let { " · ${it.text}" } ?: "")),
                "FROM" to p.origin,
            )) {
                Column {
                    Line(k, label.copy(lineHeight = 1.3.em))
                    Line(v, small)
                }
            }
            Column {
                Line("BYTES", label.copy(lineHeight = 1.3.em))
                Line(p.sizes, small)
            }
            // The keys before the bytes, which may run to hundreds of lines.
            StepKey("OLDER", true, p.older, Modifier.fillMaxWidth(), onStep)
            Line(
                p.position,
                label.copy(lineHeight = 1.3.em, textAlign = TextAlign.Center),
                Modifier.fillMaxWidth().semantics { contentDescription = p.positionSpoken },
            )
            StepKey("NEWER", false, p.newer, Modifier.fillMaxWidth(), onStep)
            Column {
                Line("SENT", label.copy(lineHeight = 1.3.em))
                HexBlock("", p.command, "", false, chars + 2, small, offsets(p, chars + 2))
            }
            Column {
                Line("ANSWER", label.copy(lineHeight = 1.3.em))
                HexBlock("", p.answer, p.sw, p.error, chars + 2, small, offsets(p, chars + 2))
                if (p.meaning.isNotEmpty()) Line(p.meaning, small.copy(color = if (p.error) Glass.error else Glass.text))
            }
        }
    }
}

/** Bytes after their arrow; the lines after the first start in the same column as the first. */
@Composable
private fun Bytes(arrow: String, bytes: String, sw: String?, error: Boolean) {
    val text = bytesText(arrow, bytes, sw, error, LocalPlate.current.glass) ?: return
    BasicText(text, style = Grid.small, maxLines = BYTE_LINES, overflow = TextOverflow.Ellipsis)
}

/** The most lines a command's or an answer's bytes take; the rest is in the exchange's page. */
private const val BYTE_LINES = 4

/** What [Bytes] shows, on [glass]: null for nothing yet, no arrow alone. */
private fun bytesText(arrow: String, bytes: String, sw: String?, error: Boolean, glass: GlassColors): AnnotatedString? {
    if (bytes.isEmpty() && sw.isNullOrEmpty()) return null
    // In ems, as the glyphs: the next lines start under the first's bytes at any font scale.
    val indent = (CH_EM * 2).em
    return buildAnnotatedString {
        withStyle(ParagraphStyle(textIndent = TextIndent(firstLine = 0.sp, restLine = indent))) {
            withStyle(SpanStyle(color = glass.label)) { append(arrow) }
            append(bytes)
            if (!sw.isNullOrEmpty()) {
                if (bytes.isNotEmpty()) append(' ')
                withStyle(SpanStyle(fontWeight = FontWeight.Bold, color = if (error) glass.error else glass.text)) { append(sw) }
            }
        }
    }
}

private fun Modifier.rule(color: Color) = drawBehind {
    drawLine(color, Offset(0f, size.height - 0.5f), Offset(size.width, size.height - 0.5f), 1.dp.toPx())
}

@Composable
private fun DeadlineBar(fraction: Float) {
    val ink = Glass.text
    val glow = LocalPlate.current.glass.glow
    Box(
        Modifier.padding(top = 10.dp).fillMaxWidth().height(6.dp)
            .background(Glass.line, RoundedCornerShape(3.dp)),
    ) {
        Box(
            Modifier.fillMaxWidth(fraction).height(6.dp)
                .drawBehind { glow(Offset(size.width, size.height / 2), 8.dp.toPx(), ink, 0.8f * glow) }
                .background(ink, RoundedCornerShape(3.dp)),
        )
    }
}

@Composable
fun BadgeChip(badge: Badge) {
    val glass = LocalPlate.current.glass
    val (ink, fill, border) = when (badge.style) {
        BadgeStyle.OUTLINE -> Triple(glass.text, Color.Transparent, glass.text)
        BadgeStyle.FILLED -> Triple(glass.badgeInk, glass.badgeFill, glass.text)
        BadgeStyle.FAULT -> Triple(glass.faultInk, glass.faultFill, glass.text)
    }
    Box(
        Modifier.background(fill, RoundedCornerShape(4.dp)).border(1.dp, border, RoundedCornerShape(4.dp))
            .padding(horizontal = 6.dp),
    ) {
        Line(badge.text, Grid.small.copy(fontSize = 11.sp, lineHeight = 18.sp, letterSpacing = 0.1.em, color = ink), maxLines = 1)
    }
}

@Composable
private fun RowsDisplay(c: Content.Rows, onForget: (String) -> Unit) {
    Column(Modifier.fillMaxWidth()) {
        Spacer(Modifier.height(10.dp))
        Line(c.title, label)
        c.fingerprint?.let { groups ->
            BasicText(
                groups.joinToString("\n"),
                Modifier.padding(top = 2.dp, bottom = 8.dp).semantics {
                    contentDescription = "Value " + groups.joinToString(" ").toCharArray().joinToString(" ")
                },
                style = Grid.large.copy(
                    fontSize = 30.sp, lineHeight = 40.sp, letterSpacing = 0.14.em,
                    shadow = LocalPlate.current.glass.glow.takeIf { it > 0f }?.let { Shadow(Glass.text.copy(alpha = 0.55f * it), Offset.Zero, 10f) },
                ),
            )
        }
        for (row in c.rows) if (c.numbered) NumberedLine(row) else KeyValueLine(row, onForget)
        (c.antenna as? Antenna.Declared)?.let { AntennaBlock(it) }
        if (c.antenna == Antenna.NotGiven || c.antenna == Antenna.NotBeforeAndroid14) {
            KeyValueLine(KeyValue("ANTENNA", if (c.antenna == Antenna.NotGiven) "NOT GIVEN BY THE PHONE" else "NOT GIVEN BEFORE ANDROID 14"))
        }
        c.note?.let {
            BasicText(
                it,
                Modifier.padding(top = 10.dp),
                style = TextStyle(fontFamily = Fonts.ubuntu, fontSize = 13.sp, lineHeight = 19.sp, color = Glass.label),
            )
        }
    }
}

/**
 * A key and its value. The key stands on the value's first line. A value that fits on its line
 * ends at the right; a longer one starts after the key and wraps there, its lines flush left. A
 * value whose widest group (bytes, a word) doesn't fit beside the key goes under it, rather than
 * break the group, as does the value of a key longer than two thirds of the row (a PC's name).
 */
@Composable
private fun KeyValueLine(row: KeyValue, onForget: (String) -> Unit = {}) {
    val forget = row.forget
    val gap = ch(2f)
    Column(
        Modifier.fillMaxWidth().rule(Glass.line)
            .then(
                if (forget != null) {
                    Modifier.heightIn(min = 48.dp).clickable(role = Role.Button, onClickLabel = "Forget ${row.key}") { onForget(forget) }
                } else {
                    Modifier
                },
            ),
        verticalArrangement = Arrangement.Center,
    ) {
        Layout(
            content = {
                // A row that can be touched: its key, a PC's name, as bright as its value, and a mark at its end as in LOG.
                Line(row.key, (if (forget != null) Grid.small else label).copy(lineHeight = 21.sp), maxLines = 1)
                Line(row.value, Grid.small.copy(lineHeight = 21.sp))
                if (forget != null) Line("›", Grid.small.copy(lineHeight = 21.sp, color = Glass.label), Modifier.clearAndSetSemantics { }, maxLines = 1)
            },
        ) { measurables, constraints ->
            val loose = constraints.copy(minWidth = 0, minHeight = 0)
            val space = gap.roundToPx()
            val mark = measurables.getOrNull(2)?.measure(loose)
            val end = constraints.maxWidth - (mark?.let { it.width + space / 2 } ?: 0)
            // A long key, a PC's name, leaves the value a third of the row at least; one longer still has the row, the value under it.
            val keyWant = measurables[0].maxIntrinsicWidth(Constraints.Infinity)
            val keyWidth = minOf(keyWant, end * 2 / 3)
            val under = keyWant > keyWidth || measurables[1].minIntrinsicWidth(Constraints.Infinity) > end - keyWidth - space
            val key = measurables[0].measure(loose.copy(maxWidth = if (under) end else end * 2 / 3))
            val value = measurables[1].measure(loose.copy(maxWidth = if (under) end else maxOf(0, end - key.width - space)))
            val valueTop = if (under) key.height else 0
            // A text that wraps takes the whole width it was given: placed from the right, it starts after the key.
            layout(constraints.maxWidth, maxOf(key.height, valueTop + value.height)) {
                key.place(0, 0)
                value.place(end - value.width, valueTop)
                mark?.place(constraints.maxWidth - mark.width, 0)
            }
        }
        row.detail?.let { Line(it, Grid.small.copy(lineHeight = 18.sp, color = Glass.label), Modifier.padding(bottom = 4.dp)) }
    }
}

/** A step of a sequence: its number in a column of its own, its text wrapping under itself. */
@Composable
private fun NumberedLine(row: KeyValue) {
    Row(Modifier.fillMaxWidth().rule(Glass.line)) {
        Line(row.key, label.copy(lineHeight = 21.sp), Modifier.width(ch(3f)), maxLines = 1)
        Line(row.value, Grid.small.copy(lineHeight = 21.sp), Modifier.weight(1f))
    }
}

@Composable
private fun AntennaBlock(a: Antenna.Declared) {
    Row(Modifier.padding(top = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        AntennaSketch(a)
        Spacer(Modifier.width(14.dp))
        Column(
            Modifier.semantics {
                contentDescription = "The antenna is ${a.xMm} millimetres from the left and ${a.yMm} from the top, seen from " +
                    "the screen, on a phone ${a.deviceWidthMm} by ${a.deviceHeightMm} millimetres"
            },
        ) {
            val small = Grid.small.copy(lineHeight = 18.sp)
            Line("ANTENNA AT X ${a.xMm}, Y ${a.yMm} MM", small)
            Line("FROM THE TOP LEFT, SCREEN SIDE", small.copy(color = Glass.label))
            Line("ON A PHONE OF ${a.deviceWidthMm} × ${a.deviceHeightMm} MM", small.copy(color = Glass.label))
        }
    }
}

/**
 * A message: its title, the card's mark when the phone declares its antenna, its text. The mark
 * is placed so that its middle falls over the antenna, below the title; an arrow points up to an
 * antenna above it. Taller than the display, the message scrolls; the mark is placed from the
 * message as it stands unscrolled, and stays where it is in it as it scrolls. With large fonts
 * ([plain]), the display scrolls it: the scroll is added back to the message's place.
 */
@Composable
private fun MessageDisplay(m: Content.Message, plain: Boolean) {
    var origin by remember { mutableStateOf<Offset?>(null) }
    if (plain) {
        val outer = LocalDisplayScroll.current
        MessageLayout(
            m, origin,
            Modifier.fillMaxWidth().onGloballyPositioned { origin = it.positionInRoot() + Offset(0f, (outer?.value ?: 0).toFloat()) },
            // What the display shows unscrolled: an antenna below it gets no mark, which would show only scrolled, off it.
            below = outer?.viewportSize?.takeIf { it > 0 } ?: Constraints.Infinity,
        )
        return
    }
    val scroll = remember(m.title, m.text) { ScrollState(0) }
    BoxWithConstraints(Modifier.fillMaxSize().onGloballyPositioned { origin = it.positionInRoot() }) {
        MessageLayout(
            m, origin,
            Modifier.fillMaxWidth().fadeUnder(scroll, gap = 4.dp, height = 14.dp).verticalScroll(scroll).padding(end = 6.dp),
            viewport = constraints.maxHeight,
        )
        ScrollBar(scroll)
    }
}

/**
 * Where a message's mark goes: over the antenna, an arrow up to it, or none, the antenna below the
 * display or out of reach.
 */
private enum class Side { OVER, ABOVE, BELOW, UNPLACED }

/**
 * The message laid out from [origin], its top on the screen unscrolled. When its text would end
 * below the [viewport], it comes before the mark: what to do shows first. Only the text's start
 * that [Content.Message.mustShow] gives counts: the rest may scroll, under a mark over the antenna.
 * The mark shows only where it covers the antenna, its middle at most half its size away: just
 * under the title it can't rise higher. An antenna above that, over the display's width, gets an
 * arrow up to it and the words of [Content.Message.above]; one lower than [below] (the
 * [viewport], or what the display shows when it scrolls the message), those of
 * [Content.Message.below]; any other, off the screen on a side or with the screen's size unknown,
 * those of [Content.Message.unplaced]. Nothing shows until the display's place is known.
 */
@Composable
private fun MessageLayout(m: Content.Message, origin: Offset?, modifier: Modifier, viewport: Int = Constraints.Infinity, below: Int = viewport) {
    val screen = LocalScreen.current
    // The antenna's place on the screen, off it too; null when the screen's size is unknown.
    val antenna = remember(m.target, screen) {
        if (m.target != null && screen != null) AntennaMark.position(m.target, screen) else null
    }
    val gap = with(LocalDensity.current) { 10.dp.roundToPx() }
    val beside = with(LocalDensity.current) { 6.dp.roundToPx() }
    val measurer = rememberTextMeasurer()
    val small = Grid.small.copy(fontSize = 11.sp, lineHeight = 14.sp, letterSpacing = 0.14.em)
    val words = TextStyle(fontFamily = Fonts.ubuntu, fontSize = 14.sp, lineHeight = 21.sp, color = Glass.warm)
    SubcomposeLayout(modifier) { constraints ->
        val width = constraints.maxWidth
        // A mark drawn before the display's place is known would jump: nothing until then.
        if (m.target != null && origin == null) return@SubcomposeLayout layout(width, 0) {}
        val loose = constraints.copy(minWidth = 0, minHeight = 0, maxHeight = Constraints.Infinity)
        val title = subcompose("title") {
            BasicText(
                m.title,
                style = Grid.large.copy(lineHeight = 30.sp, letterSpacing = 0.12.em, color = if (m.alarm) Glass.error else Glass.text, lineBreak = LineBreak.Heading),
            )
        }.single().measure(loose)
        val titleTop = gap
        val titleBottom = titleTop + title.height
        val top = titleBottom + gap
        // The antenna in the message's own coordinates, unscrolled.
        val at = if (antenna != null && origin != null) Offset(antenna.first - origin.x, antenna.second - origin.y) else null
        // How far a text goes, and how far its start that must show, at this width.
        fun heights(text: String, mustShow: Int?): Pair<Int, Int> {
            val l = measurer.measure(text, words, constraints = Constraints(maxWidth = width))
            val needed = mustShow?.takeIf { it in 1 until text.length }?.let { l.getLineBottom(l.getLineForOffset(it - 1)).roundToInt() }
            return l.size.height to (needed ?: l.size.height)
        }
        val markSize = CardTargetSize.toSize()
        val arrowSize = AntennaArrowSize.toSize()
        var side = when {
            m.target == null -> Side.OVER
            at == null || at.x < 0 || at.x > width -> Side.UNPLACED
            at.y < top -> Side.ABOVE
            at.y > below -> Side.BELOW
            else -> Side.OVER
        }
        var targetX = 0
        var targetY = top
        var markFirst = true
        if (m.target != null && side == Side.OVER && at != null) {
            targetX = (at.x - markSize.width / 2).roundToInt().coerceIn(0, maxOf(0, width - markSize.width.roundToInt()))
            targetY = maxOf(top, (at.y - markSize.height / 2).roundToInt())
            val (full, needed) = heights(m.text, m.mustShow)
            if (targetY + markSize.height + gap + needed > viewport) {
                // Short: what to do first, the mark after it, as low as the antenna asks.
                markFirst = false
                targetY = maxOf(targetY, top + full + gap)
            }
            val off = Offset(targetX + markSize.width / 2 - at.x, targetY + markSize.height / 2 - at.y)
            if (abs(off.x) > markSize.width / 2 + 1 || abs(off.y) > markSize.height / 2 + 1) side = Side.UNPLACED
        }
        var arrowX = 0
        var arrowY = top
        var arrowFirst = true
        val aside = when (side) {
            Side.OVER -> null
            Side.ABOVE -> m.above
            Side.BELOW -> m.below
            Side.UNPLACED -> m.unplaced
        }
        val text = aside?.text ?: m.text
        val footText = aside?.foot ?: m.foot
        if (side == Side.ABOVE && at != null) {
            arrowX = (at.x - arrowSize.width / 2).roundToInt().coerceIn(0, maxOf(0, width - arrowSize.width.roundToInt()))
            val (full, needed) = heights(text, aside?.mustShow)
            if (arrowY + arrowSize.height + gap + needed > viewport) {
                // Short: what to do first, the arrow after it.
                arrowFirst = false
                arrowY = top + full + gap
            }
        }
        val parts = subcompose(side) {
            when {
                side == Side.ABOVE -> {
                    AntennaArrow(Modifier.testTag("antenna-arrow"))
                    Line("ANTENNA ABOVE", small)
                }
                side == Side.OVER && m.target != null -> CardTarget(Modifier.testTag("card-mark")) {
                    Line("THE CARD’S MIDDLE", small, Modifier.align(Alignment.BottomStart).padding(start = 12.dp, bottom = 6.dp))
                }
            }
            BasicText(text, style = words)
            if (footText.isNotEmpty()) Line(footText, label)
        }.map { it.measure(loose) }
        val arrow = if (side == Side.ABOVE) parts[0] else null
        val arrowLabel = if (side == Side.ABOVE) parts[1] else null
        val target = if (side == Side.OVER && m.target != null) parts[0] else null
        val body = parts[if (arrow != null) 2 else if (target != null) 1 else 0]
        val foot = if (footText.isNotEmpty()) parts.last() else null
        val textTop = when {
            target != null && markFirst -> targetY + target.height + gap
            arrow != null && arrowFirst -> arrowY + arrow.height + gap
            else -> top
        }
        if (target != null && !markFirst) targetY = maxOf(targetY, textTop + body.height + gap)
        if (arrow != null && !arrowFirst) arrowY = textTop + body.height + gap
        // The arrow's words on the side with room for them.
        val labelX = if (arrow != null && arrowLabel != null) {
            if (arrowX + arrow.width + beside + arrowLabel.width <= width) arrowX + arrow.width + beside else maxOf(0, arrowX - beside - arrowLabel.width)
        } else {
            0
        }
        val bottom = maxOf(textTop + body.height, target?.let { targetY + it.height } ?: 0, arrow?.let { arrowY + it.height } ?: 0)
        val footTop = bottom + gap
        layout(width, if (foot != null) footTop + foot.height else bottom) {
            title.place(0, titleTop)
            target?.place(targetX, targetY)
            arrow?.place(arrowX, arrowY)
            if (arrow != null) arrowLabel?.place(labelX, arrowY + arrow.height - arrowLabel.height)
            body.place(0, textTop)
            foot?.place(0, footTop)
        }
    }
}

/**
 * With a large font size, the display gives up its instrument layout for a plain list of what the
 * exchange is, each line under its name, rather than cut its values. A fault is listed as one:
 * no readout of dashes, its command by name on a line of its own.
 */
@Composable
private fun PlainExchange(p: ExchangePanel, onOpen: (ExchangeKey) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(top = 10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        val values = listOfNotNull(
            (p.readout.label to listOf(p.readout.digits, p.readout.unit).filter { it.isNotEmpty() }.joinToString(" ")).takeIf { p.readoutListed },
            "EXCHANGE" to p.counter,
            // A fault's badge names its line: not said twice.
            p.nameKey to (p.name + (p.badge?.takeIf { it.text != p.nameKey }?.let { " · ${it.text}" } ?: "")),
            p.commandName?.let { "COMMAND" to it },
            p.originKey to (p.listedOrigin ?: p.origin),
            "SENT" to p.command,
            "ANSWER" to listOf(p.answer, p.sw).filter { it.isNotEmpty() }.joinToString(" "),
            "MEANING" to p.meaning,
        ).filter { it.second.isNotEmpty() }
        for ((k, v) in values) {
            Column {
                Line(k, label.copy(lineHeight = 1.3.em))
                // The card gone, the values are the past's: dimmed, under the label that says so.
                Line(
                    v,
                    Grid.small.copy(lineHeight = 1.3.em, color = if (k == "MEANING" && p.error) Glass.error else Glass.text),
                    Modifier.dim(p, LocalPlate.current.glass.stale),
                )
            }
        }
        if (p.previous.isNotEmpty()) {
            Column {
                Line("BEFORE", label.copy(lineHeight = 1.3.em))
                for (row in p.previous) PlainRow(row, onOpen)
            }
        }
    }
}
