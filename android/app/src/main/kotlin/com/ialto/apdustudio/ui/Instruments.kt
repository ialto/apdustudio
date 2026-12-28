// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.ui

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.ialto.apdustudio.model.LampColor
import com.ialto.apdustudio.model.TraceBar
import com.ialto.apdustudio.nfc.Antenna
import kotlin.math.log10
import kotlin.math.tan

fun LampColor.color(): Color = when (this) {
    LampColor.GREEN -> Lamps.green
    LampColor.AMBER -> Lamps.amber
    LampColor.RED -> Lamps.red
}

/** A lamp's lens unlit, on this plate. */
fun Plate.lampOff(lamp: LampColor): Color = when (lamp) {
    LampColor.GREEN -> lampOffGreen
    LampColor.AMBER -> lampOffAmber
    LampColor.RED -> lampOffRed
}

/** A glow: a radial gradient behind what is lit, not a blur computed at each frame. */
fun DrawScope.glow(center: Offset, radius: Float, color: Color, strength: Float) {
    if (strength <= 0f) return
    drawCircle(
        Brush.radialGradient(
            listOf(color.copy(alpha = 0.55f * strength), color.copy(alpha = 0.18f * strength), Color.Transparent),
            center = center,
            radius = radius,
        ),
        radius = radius,
        center = center,
    )
}

/**
 * A lamp: lit, it glows as much as the plate lets it; unlit, its lens is [off]. It fades in a
 * tenth of a second, unless the system asks for less motion. 12 points with its rim, as the
 * mockup draws it.
 */
@Composable
fun LampDot(on: Boolean, color: Color, off: Color, modifier: Modifier = Modifier) {
    val plate = LocalPlate.current
    val reduced = LocalReducedMotion.current
    val level by animateFloatAsState(if (on) 1f else 0f, tween(if (reduced) 0 else 100), label = "lamp")
    Canvas(modifier.size(12.dp)) {
        val c = Offset(size.width / 2, size.height / 2)
        glow(c, 11.dp.toPx(), color, level * plate.glow)
        drawCircle(plate.ledRim, radius = size.minDimension / 2, center = c)
        val inner = size.minDimension / 2 - 2.dp.toPx()
        drawCircle(lerp(off, color, level), radius = inner, center = c)
        if (level < 1f) {
            // Unlit, a lamp sits in its socket: a shade at its top.
            drawCircle(
                Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.35f * (1 - level)), Color.Transparent), c.y - inner, c.y),
                radius = inner,
                center = c,
            )
        }
    }
}

private fun lerp(a: Color, b: Color, t: Float) = Color(
    red = a.red + (b.red - a.red) * t,
    green = a.green + (b.green - a.green) * t,
    blue = a.blue + (b.blue - a.blue) * t,
    alpha = a.alpha + (b.alpha - a.alpha) * t,
)

/** Which segments each character lights, a to g. */
private val SEGMENTS = mapOf(
    '0' to "abcdef", '1' to "bc", '2' to "abdeg", '3' to "abcdg", '4' to "bcfg", '5' to "acdfg",
    '6' to "acdefg", '7' to "abc", '8' to "abcdefg", '9' to "abcdfg", '-' to "g", ' ' to "",
)

/** A digit's segments and decimal point, lit or not. */
class Digit(val lit: String, val point: Boolean)

/** [text] as [count] seven-segment digits, right-aligned; a point lights the digit before it. */
fun digitsOf(text: String, count: Int = 4): List<Digit> {
    val out = mutableListOf<Digit>()
    for (ch in text) {
        if (ch == '.' && out.isNotEmpty()) {
            out[out.size - 1] = Digit(out.last().lit, true)
        } else {
            out += Digit(SEGMENTS[ch] ?: "", false)
        }
    }
    // More digits than the readout has: dashes, never a figure cut to its last digits.
    if (out.size > count) return List(count) { Digit(SEGMENTS['-'] ?: "", false) }
    while (out.size < count) out.add(0, Digit("", false))
    return out
}

/** A segment's place in a digit of 26 by 48 points: left, top, width, height. */
private val SEGMENT_BOXES = mapOf(
    'a' to Rect(4f, 0f, 22f, 4f), 'b' to Rect(22f, 3f, 26f, 22f), 'c' to Rect(22f, 26f, 26f, 45f),
    'd' to Rect(4f, 44f, 22f, 48f), 'e' to Rect(0f, 26f, 4f, 45f), 'f' to Rect(0f, 3f, 4f, 22f),
    'g' to Rect(4f, 22f, 22f, 26f),
)

/** Unlit segments stay faintly visible, as on a fluorescent display, or a reflective one. */
private const val GHOST = 0.07f

/**
 * The large digits: drawn as seven segments, sharp at any density, leaning 6 degrees as a
 * display's figures do.
 */
@Composable
fun SevenSegments(text: String, modifier: Modifier = Modifier, count: Int = 4) {
    val digits = remember(text, count) { digitsOf(text, count) }
    val width = (26 * count + 7 * (count - 1) + 6).dp
    val ink = Glass.text
    val glow = LocalPlate.current.glass.glow
    Canvas(modifier.size(width, 48.dp)) {
        val unit = 1.dp.toPx()
        val slant = tan(Math.toRadians(-6.0)).toFloat()
        drawIntoCanvas { canvas ->
            canvas.nativeCanvas.save()
            canvas.nativeCanvas.translate(0f, size.height)
            canvas.nativeCanvas.skew(slant, 0f)
            canvas.nativeCanvas.translate(0f, -size.height)
        }
        digits.forEachIndexed { i, digit ->
            val left = i * 33f * unit
            for ((name, box) in SEGMENT_BOXES) {
                segment(box, left, unit, ink, if (name in digit.lit) 1f else GHOST, glow)
            }
            segment(Rect(29f, 44f, 33f, 48f), left, unit, ink, if (digit.point) 1f else GHOST, glow = 0f)
        }
        drawIntoCanvas { it.nativeCanvas.restore() }
    }
}

/** A segment in [ink], [alpha] lit, glowing as strongly as [glow] says. */
private fun DrawScope.segment(box: Rect, left: Float, unit: Float, ink: Color, alpha: Float, glow: Float) {
    val r = Rect(left + box.left * unit, box.top * unit, left + box.right * unit, box.bottom * unit)
    if (glow > 0f) {
        val spread = 3f * unit
        drawRoundRect(
            ink.copy(alpha = 0.22f * alpha * glow),
            topLeft = Offset(r.left - spread, r.top - spread),
            size = Size(r.width + 2 * spread, r.height + 2 * spread),
            cornerRadius = CornerRadius(4f * unit),
        )
    }
    drawRoundRect(ink.copy(alpha = alpha), topLeft = r.topLeft, size = r.size, cornerRadius = CornerRadius(2f * unit))
}

/**
 * The commands of the last 10 seconds: a bar each, placed when it was sent, as high as it took
 * on a log scale from 1 ms to 1 s. An outlined bar is a command that isn't a reading command;
 * a red one ended in an error. On paper, the bars are ink and don't glow.
 */
@Composable
fun TracePlot(bars: List<TraceBar>, spanMs: Long, modifier: Modifier = Modifier, dim: Boolean = false, note: String? = null) {
    val measurer = rememberTextMeasurer()
    val glass = LocalPlate.current.glass
    val scaleStyle = remember(glass) { TextStyle(fontFamily = Fonts.mono, fontSize = 9.sp, color = glass.faint) }
    val noteStyle = remember(glass) { TextStyle(fontFamily = Fonts.mono, fontSize = 10.5.sp, letterSpacing = 0.12.em, color = glass.faint) }
    Canvas(modifier) {
        val w = size.width
        val h = size.height
        val dash = PathEffect.dashPathEffect(floatArrayOf(3.dp.toPx(), 3.dp.toPx()))
        // Where a bar's top stands for 1 s, 100 ms and 10 ms, on the log scale below.
        val scale = listOf("1 S" to 0f, "100 MS" to 1f / 3, "10 MS" to 2f / 3)
        for ((_, f) in scale) {
            drawLine(glass.line, Offset(0f, h * f), Offset(w, h * f), 1.dp.toPx(), pathEffect = dash)
        }
        drawLine(glass.lineStrong, Offset(0f, h - 0.5f), Offset(w, h - 0.5f), 1.dp.toPx())
        // Each label just under its line, clear of it: the top line has no room above.
        val labels = scale.map { (text, f) -> measurer.measure(text, scaleStyle) to f }
        for ((layout, f) in labels) drawText(layout, topLeft = Offset(0f, h * f + 2.dp.toPx()))
        // The plot starts after the widest label: no bar runs over one.
        val origin = labels.maxOf { it.first.size.width } + 6.dp.toPx()
        note?.let {
            // Between the 10 ms line and the foot, clear of both.
            val layout = measurer.measure(
                it, noteStyle, overflow = TextOverflow.Ellipsis, maxLines = 1,
                constraints = Constraints(maxWidth = maxOf(0, (w - origin).toInt())),
            )
            drawText(layout, topLeft = Offset(origin, h * 2 / 3 + (h / 3 - layout.size.height) / 2))
        }
        val full = 5.dp.toPx()
        val xs = bars.map { origin + (1f - it.ageMs.toFloat() / spanMs) * (w - origin - full) }
        // Bars that would touch are narrowed to keep a 1 dp gap at their usual spacing, and lose their glow.
        val spacing = xs.sorted().zipWithNext { a, b -> b - a }.sorted().let { if (it.isEmpty()) Float.MAX_VALUE else it[it.size / 2] }
        val barWidth = (spacing - 1.dp.toPx()).coerceIn(2.dp.toPx(), full)
        val glows = barWidth >= full && glass.glow > 0f
        // Dimmed, the bars only: the scale stays legible.
        val alpha = if (dim) glass.traceDim else 1f
        for ((bar, x) in bars.zip(xs)) {
            val level = (log10(maxOf(1.0, bar.ms)) / 3).coerceIn(0.08, 1.0).toFloat()
            val top = h * (1 - level)
            val color = (if (bar.error) glass.barError else glass.bar).let { it.copy(alpha = it.alpha * alpha) }
            if (bar.outlined) {
                val s = minOf(1.5.dp.toPx(), barWidth / 2)
                drawRoundRect(
                    color,
                    topLeft = Offset(x + s / 2, top + s / 2),
                    size = Size(barWidth - s, h - top - s / 2),
                    cornerRadius = CornerRadius(minOf(2.dp.toPx(), barWidth / 2)),
                    style = Stroke(s),
                )
            } else {
                if (glows) {
                    drawRoundRect(
                        color.copy(alpha = color.alpha * 0.25f * glass.glow),
                        topLeft = Offset(x - 2.dp.toPx(), top - 2.dp.toPx()),
                        size = Size(barWidth + 4.dp.toPx(), h - top + 2.dp.toPx()),
                        cornerRadius = CornerRadius(3.dp.toPx()),
                    )
                }
                drawRoundRect(color, topLeft = Offset(x, top), size = Size(barWidth, h - top), cornerRadius = CornerRadius(minOf(2.dp.toPx(), barWidth / 2)))
            }
            if (bar.marked) {
                // The exchange being read: a pointer over its bar, at the plot's top.
                val tip = 7.dp.toPx()
                val mark = Path().apply {
                    moveTo(x + barWidth / 2 - tip / 2, 0f)
                    lineTo(x + barWidth / 2 + tip / 2, 0f)
                    lineTo(x + barWidth / 2, tip * 0.8f)
                    close()
                }
                drawPath(mark, glass.text)
                drawLine(glass.text.copy(alpha = 0.5f), Offset(x + barWidth / 2, tip), Offset(x + barWidth / 2, top - 3.dp.toPx()), 1.dp.toPx(),
                    pathEffect = PathEffect.dashPathEffect(floatArrayOf(2.dp.toPx(), 2.dp.toPx())))
            }
        }
    }
}

/** Breathes from 45 % to full while looking for something, unless the system asks for less motion. */
@Composable
fun breathing(active: Boolean): Float {
    if (!active || LocalReducedMotion.current) return 1f
    val transition = rememberInfiniteTransition(label = "breathe")
    val value by transition.animateFloat(
        0.45f, 1f, infiniteRepeatable(tween(1400), RepeatMode.Reverse), label = "breathe",
    )
    return value
}

/** The card bay's card: solid in the plate's accent in place, dashed while there is none. */
@Composable
fun CardShape(inPlace: Boolean, searching: Boolean, modifier: Modifier = Modifier) {
    val plate = LocalPlate.current
    val alpha = breathing(searching)
    Canvas(modifier.size(52.dp, 36.dp)) {
        val stroke = 1.5.dp.toPx()
        val color = if (inPlace) plate.accent else plate.sub
        if (inPlace) {
            glow(Offset(size.width / 2, size.height / 2), 34.dp.toPx(), plate.accent, 0.45f * plate.accentGlow)
            if (plate.accentFill.alpha > 0f) {
                drawRoundRect(
                    plate.accentFill,
                    topLeft = Offset(stroke / 2, stroke / 2),
                    size = Size(size.width - stroke, size.height - stroke),
                    cornerRadius = CornerRadius(6.dp.toPx()),
                )
            }
        }
        val dash = if (inPlace) null else PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 3.dp.toPx()))
        drawRoundRect(
            color.copy(alpha = alpha),
            topLeft = Offset(stroke / 2, stroke / 2),
            size = Size(size.width - stroke, size.height - stroke),
            cornerRadius = CornerRadius(6.dp.toPx()),
            style = Stroke(stroke, pathEffect = dash),
        )
        drawRoundRect(
            color.copy(alpha = alpha),
            topLeft = Offset(8.dp.toPx(), 10.dp.toPx()),
            size = Size(12.dp.toPx(), 10.dp.toPx()),
            cornerRadius = CornerRadius(2.dp.toPx()),
            style = Stroke(stroke),
        )
    }
}

/** A screw at a corner of the faceplate. */
@Composable
fun Screw(modifier: Modifier = Modifier) {
    val plate = LocalPlate.current
    Canvas(modifier.size(9.dp)) {
        drawCircle(
            Brush.radialGradient(
                listOf(plate.screwLight, plate.screwDark),
                center = Offset(size.width * 0.35f, size.height * 0.35f),
                radius = size.width * 0.8f,
            ),
        )
    }
}

/** The phone seen from the screen, its antenna marked where the phone declares it. */
@Composable
fun AntennaSketch(antenna: Antenna.Declared, modifier: Modifier = Modifier) {
    val label = Glass.label
    val ink = Glass.text
    Canvas(modifier.size(30.dp, 66.dp)) {
        val sx = size.width / antenna.deviceWidthMm
        val sy = size.height / antenna.deviceHeightMm
        val stroke = 1.2.dp.toPx()
        drawRoundRect(
            label,
            topLeft = Offset(stroke, stroke),
            size = Size(size.width - 2 * stroke, size.height - 2 * stroke),
            cornerRadius = CornerRadius(4.dp.toPx()),
            style = Stroke(stroke),
        )
        val c = Offset(antenna.xMm * sx, antenna.yMm * sy)
        val r = 3.dp.toPx()
        drawCircle(ink, radius = r, center = c, style = Stroke(stroke))
        drawLine(ink, Offset(c.x, c.y - 2.2f * r), Offset(c.x, c.y + 2.2f * r), stroke)
        drawLine(ink, Offset(c.x - 2.2f * r, c.y), Offset(c.x + 2.2f * r, c.y), stroke)
    }
}

/** The size of [CardTarget]. */
val CardTargetSize = androidx.compose.ui.unit.DpSize(180.dp, 100.dp)

/** The mark for the card's middle, drawn over the antenna. */
@Composable
fun CardTarget(modifier: Modifier = Modifier, label: @Composable androidx.compose.foundation.layout.BoxScope.() -> Unit = {}) {
    val alpha = breathing(true)
    val ink = Glass.text
    val glow = LocalPlate.current.glass.glow
    androidx.compose.foundation.layout.Box(modifier.size(CardTargetSize)) {
        Canvas(Modifier.size(CardTargetSize)) {
            val stroke = 2.dp.toPx()
            val color = ink.copy(alpha = alpha)
            drawRoundRect(
                Brush.radialGradient(
                    listOf(ink.copy(alpha = 0.10f * alpha * glow), Color.Transparent),
                    center = Offset(size.width / 2, size.height / 2),
                    radius = size.width * 0.6f,
                ),
                cornerRadius = CornerRadius(12.dp.toPx()),
            )
            drawRoundRect(
                color,
                topLeft = Offset(stroke / 2, stroke / 2),
                size = Size(size.width - stroke, size.height - stroke),
                cornerRadius = CornerRadius(12.dp.toPx()),
                style = Stroke(stroke, pathEffect = PathEffect.dashPathEffect(floatArrayOf(6.dp.toPx(), 4.dp.toPx()))),
            )
            val line = ink.copy(alpha = 0.55f * alpha)
            val inset = 14.dp.toPx()
            // The vertical line stops above the label, which stands at the frame's foot.
            drawLine(line, Offset(size.width / 2, inset), Offset(size.width / 2, size.height - 26.dp.toPx()), 1.dp.toPx())
            drawLine(line, Offset(inset, size.height / 2), Offset(size.width - inset, size.height / 2), 1.dp.toPx())
            drawCircle(color, radius = 9.dp.toPx() - stroke / 2, center = Offset(size.width / 2, size.height / 2), style = Stroke(stroke))
        }
        label()
    }
}

/** The size of [AntennaArrow]. */
val AntennaArrowSize = androidx.compose.ui.unit.DpSize(24.dp, 48.dp)

/**
 * An arrow up to an antenna above the display, in the card's mark's stroke: a solid head over a
 * dashed shaft, its tip at the top, its shaft in the middle of its width.
 */
@Composable
fun AntennaArrow(modifier: Modifier = Modifier) {
    val alpha = breathing(true)
    val ink = Glass.text
    Canvas(modifier.size(AntennaArrowSize)) {
        val stroke = 2.dp.toPx()
        val color = ink.copy(alpha = alpha)
        val x = size.width / 2
        val head = 9.dp.toPx()
        drawLine(color, Offset(x, stroke), Offset(x - head, stroke + head), stroke, cap = StrokeCap.Round)
        drawLine(color, Offset(x, stroke), Offset(x + head, stroke + head), stroke, cap = StrokeCap.Round)
        drawLine(
            color, Offset(x, stroke), Offset(x, size.height), stroke,
            pathEffect = PathEffect.dashPathEffect(floatArrayOf(6.dp.toPx(), 4.dp.toPx())),
        )
    }
}

/** Icons drawn from paths on a grid of 24, as the mockup's. */
@Composable
fun PathIcon(paths: List<String>, color: Color, modifier: Modifier = Modifier, size: Dp = 20.dp) {
    val parsed = remember(paths) { paths.map { PathParser().parsePathString(it).toPath() } }
    Canvas(modifier.size(size)) {
        val k = this.size.width / 24f
        withTransform({ scale(k, k, Offset.Zero) }) {
            for (p in parsed) {
                drawPath(p, color, style = Stroke(1.6f, cap = StrokeCap.Round, join = StrokeJoin.Round))
            }
        }
    }
}

object IconPaths {
    /** A toothed wheel: eight teeth from radius 6.9 to 9.4, and a hole of 3. */
    val gear = listOf(
        "M15 12a3 3 0 1 1 -6 0a3 3 0 1 1 6 0",
        "M10.33 5.3L10.69 2.69A9.4 9.4 0 0 1 13.31 2.69L13.67 5.3A6.9 6.9 0 0 1 15.55 6.09L17.66 4.49" +
            "A9.4 9.4 0 0 1 19.51 6.34L17.91 8.45A6.9 6.9 0 0 1 18.7 10.33L21.31 10.69A9.4 9.4 0 0 1 21.31 13.31" +
            "L18.7 13.67A6.9 6.9 0 0 1 17.91 15.55L19.51 17.66A9.4 9.4 0 0 1 17.66 19.51L15.55 17.91" +
            "A6.9 6.9 0 0 1 13.67 18.7L13.31 21.31A9.4 9.4 0 0 1 10.69 21.31L10.33 18.7A6.9 6.9 0 0 1 8.45 17.91" +
            "L6.34 19.51A9.4 9.4 0 0 1 4.49 17.66L6.09 15.55A6.9 6.9 0 0 1 5.3 13.67L2.69 13.31" +
            "A9.4 9.4 0 0 1 2.69 10.69L5.3 10.33A6.9 6.9 0 0 1 6.09 8.45L4.49 6.34A9.4 9.4 0 0 1 6.34 4.49" +
            "L8.45 6.09A6.9 6.9 0 0 1 10.33 5.3Z",
    )
    val back = "M15 5l-7 7l7 7"
}
