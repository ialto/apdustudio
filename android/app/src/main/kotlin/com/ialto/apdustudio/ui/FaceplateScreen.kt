// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.ialto.apdustudio.R
import com.ialto.apdustudio.model.Bay
import com.ialto.apdustudio.model.BayLook
import com.ialto.apdustudio.model.Content
import com.ialto.apdustudio.model.ExchangeKey
import com.ialto.apdustudio.model.Faceplate
import com.ialto.apdustudio.model.Lamp
import com.ialto.apdustudio.model.MainAction
import com.ialto.apdustudio.model.MainKey
import com.ialto.apdustudio.model.MainStyle
import com.ialto.apdustudio.model.Panel
import com.ialto.apdustudio.model.SoftKey
import com.ialto.apdustudio.model.View

/** What the keys do; none of them sends anything to the card. */
class FaceplateActions(
    val onKey: (View) -> Unit = {},
    val onMain: (MainAction) -> Unit = {},
    val onSettings: () -> Unit = {},
    /** A touch on any key, for the system's touch feedback. */
    val onTouch: () -> Unit = {},
    /** A PC's row was touched while pairing. */
    val onForget: (String) -> Unit = {},
    /** A past exchange's row was touched: the exchange of this request id. */
    val onOpen: (ExchangeKey) -> Unit = {},
    /** To the newer (1) or the older (-1) past exchange. */
    val onStep: (Int) -> Unit = {},
)

/** From this font scale, the display gives up its instrument layout for a plain list. */
const val LARGE_FONT = 1.3f

/**
 * The faceplate, from top to bottom: the nameplate, the lamps, the display, the trace, the card
 * bay, the soft keys and the main key.
 */
@Composable
fun FaceplateScreen(plate: Faceplate, actions: FaceplateActions, modifier: Modifier = Modifier) {
    val p = LocalPlate.current
    val plain = LocalDensity.current.fontScale >= LARGE_FONT
    Box(modifier.fillMaxSize().background(Brush.verticalGradient(listOf(p.plateTop, p.plateBottom)))) {
        Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing)) {
            Screw(Modifier.align(Alignment.TopStart).offset(7.dp, 7.dp))
            Screw(Modifier.align(Alignment.TopEnd).offset((-7).dp, 7.dp))
            Screw(Modifier.align(Alignment.BottomStart).offset(7.dp, (-7).dp))
            Screw(Modifier.align(Alignment.BottomEnd).offset((-7).dp, (-7).dp))
            Column(
                Modifier.fillMaxSize().padding(horizontal = 16.dp, vertical = 18.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Nameplate(actions)
                LampStrip(plate.lamps)
                DisplayGlass(plate, plain, Modifier.weight(1f), actions)
                TraceWindow(plate, plain)
                CardBay(plate.bay)
                SoftKeys(plate.keys, actions)
                MainButton(plate.main, actions)
            }
        }
    }
}

@Composable
private fun Nameplate(actions: FaceplateActions) {
    val p = LocalPlate.current
    Row(Modifier.fillMaxWidth().height(48.dp), verticalAlignment = Alignment.CenterVertically) {
        Image(painterResource(R.drawable.ic_mark), contentDescription = null, modifier = Modifier.size(30.dp))
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}, verticalArrangement = Arrangement.spacedBy(2.dp)) {
            BasicText(
                "APDUSTUDIO",
                style = TextStyle(fontFamily = Fonts.ubuntu, fontWeight = FontWeight.Medium, fontSize = 13.sp, letterSpacing = 0.2.em, color = p.ink),
            )
            BasicText(
                "CONTACTLESS READER",
                style = TextStyle(fontFamily = Fonts.condensed, fontSize = 10.5.sp, letterSpacing = 0.22.em, color = p.sub),
            )
        }
        SquareKey(
            Modifier.clickable(role = Role.Button, onClickLabel = "Open the settings") {
                actions.onTouch()
                actions.onSettings()
            }.semantics { contentDescription = "Settings" },
        ) {
            PathIcon(IconPaths.gear, p.ink)
        }
    }
}

/** A key of 44 points drawn in a touch target of 48. */
@Composable
fun SquareKey(modifier: Modifier, content: @Composable BoxScope.() -> Unit) {
    val p = LocalPlate.current
    Box(modifier.size(48.dp), contentAlignment = Alignment.Center) {
        Box(
            Modifier.size(44.dp).clip(RoundedCornerShape(10.dp))
                .background(Brush.verticalGradient(listOf(p.keyTop, p.keyBottom)))
                .border(1.dp, p.keyBorder, RoundedCornerShape(10.dp)),
            contentAlignment = Alignment.Center,
            content = content,
        )
    }
}

@Composable
private fun LampStrip(lamps: List<Lamp>) {
    val p = LocalPlate.current
    Row(
        Modifier.fillMaxWidth()
            .drawBehind {
                drawLine(p.groove, Offset(0f, 0f), Offset(size.width, 0f), 1.dp.toPx())
                drawLine(p.groove, Offset(0f, size.height), Offset(size.width, size.height), 1.dp.toPx())
            }
            .padding(start = 4.dp, end = 4.dp, top = 8.dp, bottom = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        for (lamp in lamps) {
            Column(
                Modifier.weight(1f).clearAndSetSemantics { contentDescription = lamp.description },
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                LampDot(lamp.on, lamp.color.color(), p.lampOff(lamp.color))
                BasicText(
                    lamp.label,
                    style = TextStyle(fontFamily = Fonts.condensed, fontSize = 10.5.sp, letterSpacing = 0.14.em, color = p.sub),
                    maxLines = 1,
                )
            }
        }
    }
}

/** An inset shadow at the top of a window cut in the faceplate, [shade] dark at its darkest. */
private fun Modifier.inset(radius: Dp, shade: Float) = drawWithContent {
    drawContent()
    drawRoundRect(
        Brush.verticalGradient(listOf(Color.Black.copy(alpha = shade), Color.Transparent), 0f, 6.dp.toPx()),
        cornerRadius = CornerRadius(radius.toPx()),
    )
}

/**
 * The shade the bezel casts at the top of a light glass [radius] round, and the glass's edge, as a
 * reflective display sits under its frame; nothing on a dark glass.
 */
private fun DrawScope.glassShade(glass: GlassColors, radius: Dp) {
    if (glass.shade.alpha > 0f) {
        drawRect(Brush.verticalGradient(listOf(glass.shade, Color.Transparent), 0f, 5.dp.toPx()))
    }
    if (glass.edge.alpha > 0f) {
        val w = 1.dp.toPx()
        drawRoundRect(
            glass.edge,
            topLeft = Offset(w / 2, w / 2),
            size = Size(size.width - w, size.height - w),
            cornerRadius = CornerRadius(radius.toPx() - w / 2),
            style = Stroke(w),
        )
    }
}

/** The plate's light edge under a window [radius] round, if it has one. */
private fun Modifier.chamfer(color: Color, radius: Dp) = drawBehind {
    if (color.alpha > 0f) {
        drawLine(color, Offset(radius.toPx(), size.height + 0.5f), Offset(size.width - radius.toPx(), size.height + 0.5f), 1.dp.toPx())
    }
}

@Composable
private fun DisplayGlass(plate: Faceplate, plain: Boolean, modifier: Modifier, actions: FaceplateActions) {
    val p = LocalPlate.current
    Box(
        modifier.fillMaxWidth()
            .drawBehind {
                drawLine(p.groove, Offset(16.dp.toPx(), size.height + 0.5f), Offset(size.width - 16.dp.toPx(), size.height + 0.5f), 1.dp.toPx())
            }
            .chamfer(p.chamfer, 16.dp)
            .clip(RoundedCornerShape(16.dp))
            .background(p.bezel)
            .inset(16.dp, p.windowShade)
            .padding(6.dp),
    ) {
        val glass = p.glass
        Box(
            Modifier.fillMaxSize().clip(RoundedCornerShape(11.dp))
                .drawBehind {
                    drawRect(
                        Brush.radialGradient(
                            listOf(glass.top, glass.bottom),
                            center = Offset(size.width * 0.3f, 0f),
                            radius = 0.6f * (1.2f * size.width + 0.9f * size.height) / 2f,
                        ),
                    )
                    glassShade(glass, 11.dp)
                }
                .padding(start = 14.dp, end = 14.dp, top = 10.dp, bottom = 12.dp),
        ) {
            // With large fonts the content scrolls, never the status line: a past exchange keeps its mark.
            // Rows (CARD, PHONE, PCS, HELP) scroll at every size: a short screen hides none of them.
            // The scroll starts at the top for each view and each exchange read.
            val scroll = remember(scrollKey(plate)) { ScrollState(0) }
            val scrolls = plain || plate.content is Content.Rows
            Column(Modifier.fillMaxSize()) {
                val spoken = plate.statusSpoken
                Row(
                    // It ends where the rows end, clear of the scrollbar.
                    Modifier.fillMaxWidth().padding(end = if (scrolls) 6.dp else 0.dp).then(
                        // The past is read on demand, not announced as it changes.
                        if (spoken != null) Modifier.clearAndSetSemantics { contentDescription = spoken } else Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    ),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    // Wrapped at large fonts, the right part stays on the first line.
                    verticalAlignment = Alignment.Top,
                ) {
                    Row(Modifier.weight(1f, fill = false), verticalAlignment = Alignment.CenterVertically) {
                        plate.statusBadge?.let {
                            BadgeChip(it)
                            Spacer(Modifier.width(8.dp))
                        }
                        if (plain) {
                            BasicText(plate.status, style = Grid.small.copy(color = Glass.label))
                        } else {
                            CutToFit(plate.status, plate.statusCut, Grid.small.copy(color = Glass.label))
                        }
                    }
                    Spacer(Modifier.width(13.dp))
                    BasicText(plate.statusRight, style = Grid.small.copy(color = Glass.label), maxLines = 1)
                }
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    Column(if (scrolls) Modifier.fillMaxSize().fadeUnder(scroll, gap = 4.dp, height = 14.dp).verticalScroll(scroll).padding(end = 6.dp) else Modifier.fillMaxSize()) {
                    CompositionLocalProvider(LocalDisplayScroll provides scroll.takeIf { scrolls }) {
                    DisplayContent(
                        plate.content,
                        plain,
                        onForget = {
                            actions.onTouch()
                            actions.onForget(it)
                        },
                        onOpen = {
                            actions.onTouch()
                            actions.onOpen(it)
                        },
                        onStep = {
                            actions.onTouch()
                            actions.onStep(it)
                        },
                    )
                    }
                    }
                    if (scrolls) ScrollBar(scroll)
                }
            }
        }
    }
}

/**
 * Scrolled, the content clears the status line: hidden in its first [gap], it fades in down to
 * [height]. The fade grows over the first [height] of the scroll, so that nothing jumps as the
 * view starts to move: at the top, each view's own space stands for the gap.
 */
internal fun Modifier.fadeUnder(scroll: ScrollState, gap: Dp, height: Dp) = graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
    .drawWithContent {
        drawContent()
        val h = height.toPx()
        val grown = (scroll.value / h).coerceIn(0f, 1f)
        if (grown > 0f) {
            val hidden = Color.Black.copy(alpha = 1f - grown)
            val stops = arrayOf(0f to hidden, gap.toPx() / h to hidden, 1f to Color.Black)
            drawRect(Brush.verticalGradient(*stops, startY = 0f, endY = h), size = Size(size.width, h), blendMode = BlendMode.DstIn)
        }
    }

/**
 * What the display's scroll follows: the view (CARD, PHONE and HELP are all rows), what it
 * shows (LIVE's message, then its exchange), and which past exchange is read.
 */
private fun scrollKey(plate: Faceplate): Any {
    val content = plate.content
    return listOf(
        plate.keys.firstOrNull { it.selected }?.view,
        content::class,
        (content as? Content.Past)?.panel?.let { it.counter + it.position },
    )
}

@Composable
private fun TraceWindow(plate: Faceplate, plain: Boolean) {
    val p = LocalPlate.current
    // Framed, the trace has the display's glass inside the bezel, and keeps its content in place.
    val frame = p.traceFrame
    val glass = if (frame > 0.dp) {
        Modifier.padding(frame).clip(RoundedCornerShape(12.dp - frame)).drawBehind {
            drawRect(Brush.verticalGradient(listOf(p.glass.top, p.glass.bottom)))
            glassShade(p.glass, 12.dp - frame)
        }
    } else {
        Modifier
    }
    Box(
        Modifier.fillMaxWidth().height(92.dp).chamfer(p.chamfer, 12.dp)
            .clip(RoundedCornerShape(12.dp)).background(p.bezel).inset(12.dp, p.windowShade)
            .then(glass)
            .padding(start = 10.dp - frame, end = 10.dp - frame, top = 8.dp - frame, bottom = 6.dp - frame),
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            val head = TextStyle(fontFamily = Fonts.mono, fontSize = 10.sp, letterSpacing = 0.14.em, color = Glass.label)
            EitherSide("COMMAND TIMES, LAST 10 S", plate.traceRight, head)
            Box(
                Modifier.weight(1f).fillMaxWidth().clearAndSetSemantics {
                    contentDescription = if (plate.nothingSent) {
                        "Command times: no PC linked, nothing is sent to the card"
                    } else {
                        "Command times of the last 10 seconds: ${plate.trace.size} commands. Each bar is one command, placed when " +
                            "it was sent; its height is how long the card took, on a log scale. Outlined bars are commands that " +
                            "are not reading commands; red bars ended in an error." + (plate.traceNote?.let { " $it" } ?: "")
                    }
                },
            ) {
                TracePlot(
                    plate.trace, Panel.TRACE_MS, Modifier.fillMaxSize(),
                    dim = plate.traceDimmed,
                    note = if (plate.nothingSent) "NOTHING IS SENT TO THE CARD" else null,
                )
            }
        }
    }
}

/**
 * [text] on one line; when it doesn't fit, [cut] in it gives way first, ending in "…", and the
 * line ends in "…" only if that isn't enough. TalkBack reads it whole.
 */
@Composable
private fun CutToFit(text: String, cut: String?, style: TextStyle) {
    if (cut.isNullOrEmpty() || cut !in text) {
        BasicText(text, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis)
        return
    }
    BoxWithConstraints {
        val measurer = rememberTextMeasurer()
        val width = constraints.maxWidth
        val shown = remember(text, cut, width, style) {
            fun fits(t: String) = measurer.measure(t, style, maxLines = 1, softWrap = false).size.width <= width
            if (fits(text)) {
                text
            } else {
                (cut.length - 1 downTo 1).asSequence().map { text.replace(cut, cut.take(it).trimEnd() + "…") }.firstOrNull(::fits)
                    ?: text.replace(cut, cut.take(1) + "…")
            }
        }
        BasicText(
            shown,
            if (shown != text) Modifier.semantics { contentDescription = text } else Modifier,
            style = style,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/**
 * Two texts on one line, at its two ends; the right one gives way when they don't fit, and the
 * left one ends in an ellipsis if it doesn't fit alone.
 */
@Composable
internal fun EitherSide(left: String, right: String, style: TextStyle) {
    val gap = with(LocalDensity.current) { 12.dp.roundToPx() }
    Layout(
        content = {
            BasicText(left, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis)
            BasicText(right, style = style, maxLines = 1)
        },
        modifier = Modifier.fillMaxWidth(),
    ) { measurables, constraints ->
        val width = constraints.maxWidth
        val loose = constraints.copy(minWidth = 0)
        val wanted = measurables[0].maxIntrinsicWidth(constraints.maxHeight)
        val r = measurables[1].measure(loose)
        val both = right.isNotEmpty() && wanted + gap + r.width <= width
        val l = measurables[0].measure(loose)
        layout(width, maxOf(l.height, if (both) r.height else 0)) {
            l.place(0, 0)
            if (both) r.place(width - r.width, 0)
        }
    }
}

/**
 * A line that ends in bytes, as many whole bytes as the width holds: the first ones, an
 * ellipsis, then the last two. Never half a byte, which would read as a value. TalkBack reads it
 * whole.
 */
@Composable
private fun BytesLine(text: String, style: TextStyle) {
    val measurer = rememberTextMeasurer()
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val max = constraints.maxWidth
        val shown = remember(text, style, max, measurer) { Panel.fitBytes(text) { measurer.measure(it, style, maxLines = 1, softWrap = false).size.width <= max } }
        BasicText(
            shown,
            Modifier.semantics { if (shown != text) contentDescription = text },
            style = style,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun CardBay(bay: Bay) {
    val p = LocalPlate.current
    Row(
        Modifier.fillMaxWidth().height(62.dp).padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        CardShape(bay.look == BayLook.IN_PLACE, bay.look == BayLook.SEARCHING)
        Column(
            Modifier.weight(1f).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
            verticalArrangement = Arrangement.spacedBy(3.dp),
        ) {
            BasicText(
                bay.title,
                style = TextStyle(fontFamily = Fonts.ubuntu, fontWeight = FontWeight.Medium, fontSize = 12.sp, letterSpacing = 0.16.em, color = p.ink),
                maxLines = 1,
            )
            val line = TextStyle(fontFamily = Fonts.mono, fontSize = 12.sp, color = p.sub2)
            BytesLine(bay.line1, line)
            if (bay.line2.isNotEmpty()) BytesLine(bay.line2, line)
        }
    }
}

@Composable
private fun SoftKeys(keys: List<SoftKey>, actions: FaceplateActions) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for (key in keys) {
            LedKey(key.view.key, key.selected, Role.Tab, Modifier.weight(1f)) {
                actions.onTouch()
                actions.onKey(key.view)
            }
        }
    }
}

/**
 * A key of the plate with its lamp, lit when [selected]: the faceplate's soft keys, the theme's
 * keys in Settings. [role] says what TalkBack calls it.
 */
@Composable
internal fun LedKey(label: String, selected: Boolean, role: Role, modifier: Modifier = Modifier, onSelect: () -> Unit) {
    val p = LocalPlate.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    Box(
        modifier.height(48.dp)
            .offset { IntOffset(0, if (pressed) 1.dp.roundToPx() else 0) }
            .drawBehind {
                drawRoundRect(p.keyShadow, topLeft = Offset(0f, (if (pressed) 1 else 2).dp.toPx()), size = size, cornerRadius = CornerRadius(9.dp.toPx()))
            }
            .clip(RoundedCornerShape(9.dp))
            .background(Brush.verticalGradient(listOf(p.keyTop, p.keyBottom)))
            .border(1.dp, p.keyBorder, RoundedCornerShape(9.dp))
            .selectable(selected, interactionSource = source, indication = null, role = role, onClick = onSelect),
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Box(
                Modifier.size(14.dp, 3.dp)
                    .drawBehind {
                        if (p.ledSlot.alpha > 0f) {
                            // On a light key, the lamp sits in a dark slot, where lit and unlit tell apart.
                            val margin = Offset(3.dp.toPx(), 2.dp.toPx())
                            drawRoundRect(
                                p.ledSlot,
                                topLeft = -margin,
                                size = Size(size.width + 2 * margin.x, size.height + 2 * margin.y),
                                cornerRadius = CornerRadius(3.dp.toPx()),
                            )
                        }
                        if (selected) glow(Offset(size.width / 2, size.height / 2), 9.dp.toPx(), Lamps.amber, 0.9f * p.glow)
                    }
                    .background(if (selected) Lamps.amber else p.ledOff, RoundedCornerShape(2.dp)),
            )
            BasicText(
                label,
                style = TextStyle(fontFamily = Fonts.condensed, fontSize = 12.sp, letterSpacing = 0.16.em, color = p.keyInk),
                maxLines = 1,
            )
        }
    }
}


/** How bright a key that does nothing is. */
private const val IDLE_KEY = 0.45f
@Composable
private fun MainButton(main: MainKey, actions: FaceplateActions) {
    val p = LocalPlate.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val (top, bottom, border, shadow, ink) = when (main.style) {
        MainStyle.STOP -> listOf(MainKeys.stopTop, MainKeys.stopBottom, MainKeys.stopBorder, MainKeys.stopShadow, Color.White)
        MainStyle.SCAN -> listOf(MainKeys.scanTop, MainKeys.scanBottom, MainKeys.scanBorder, MainKeys.scanShadow, MainKeys.scanInk)
        MainStyle.PLAIN -> listOf(p.keyTop, p.keyBottom, p.keyBorder, p.keyShadow, p.keyInk)
    }
    // A key that does nothing, as on a phone with no NFC, doesn't look as if it did.
    val idle = main.action == MainAction.NONE
    Box(
        Modifier.fillMaxWidth().height(66.dp)
            .alpha(if (idle) IDLE_KEY else 1f)
            .offset { IntOffset(0, if (pressed) 2.dp.roundToPx() else 0) }
            .drawBehind {
                drawRoundRect(shadow, topLeft = Offset(0f, (if (pressed) 1 else 3).dp.toPx()), size = size, cornerRadius = CornerRadius(14.dp.toPx()))
            }
            .clip(RoundedCornerShape(14.dp))
            .background(Brush.verticalGradient(listOf(top, bottom)))
            .drawBehind { drawLine(Color.White.copy(alpha = 0.25f), Offset(14.dp.toPx(), 1f), Offset(size.width - 14.dp.toPx(), 1f), 1.dp.toPx()) }
            .border(1.dp, border, RoundedCornerShape(14.dp))
            .clickable(interactionSource = source, indication = null, role = Role.Button, enabled = !idle) {
                actions.onTouch()
                actions.onMain(main.action)
            }
            .clearAndSetSemantics {
                contentDescription = main.description
                if (idle) disabled()
            },
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            BasicText(
                main.label,
                style = TextStyle(fontFamily = Fonts.ubuntu, fontWeight = FontWeight.Bold, fontSize = 19.sp, letterSpacing = 0.32.em, color = ink),
            )
            BasicText(
                main.sub,
                Modifier.alpha(0.85f),
                style = TextStyle(fontFamily = Fonts.condensed, fontSize = 10.5.sp, letterSpacing = 0.18.em, color = ink),
                maxLines = 1,
            )
        }
    }
}
