package com.kodosi.mobile.canvas.screen

import android.graphics.Paint
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.animateRectAsState
import androidx.compose.animation.core.snap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ClipOp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.Matrix
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.asAndroidPath
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.sp
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LightColors
import com.kodosi.mobile.ui.glyph
import com.kodosi.mobile.ui.outline
import com.kodosi.mobile.ui.reducedMotion
import com.kodosi.mobile.ui.snappy
import com.kodosi.mobile.ui.tint
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

private const val ARROW = "M-1.058 2.489 A2.5 2.5 0 0 1 2.768 .009 L21.913 12.35 A5 5 0 0 1 20.535 21.372 " +
    "L16.749 22.417 A5.75 5.75 0 0 0 13.845 24.299 L11.205 27.496 A5 5 0 0 1 2.407 25.07 Z"

private val shadow = Color.Black.copy(alpha = 0.38f)

private enum class PointerSize(
    val scale: Float,
    val beside: Offset,
    val below: Offset,
    val line: Float,
    val start: Float,
    val end: Float,
    val font: Int,
    val arrowShadow: Offset,
    val nameShadow: Offset
) {
    AGENT(1f, Offset(15.5f, 21f), Offset(11f, 30.5f), 22f, 12.5f, 10f, 12, Offset(1.9f, 3.7f), Offset(1.2f, 2.4f)),
    PERSON(0.66f, Offset(10.5f, 14.5f), Offset(7f, 20f), 19f, 11f, 9f, 11, Offset(1.2f, 2.4f), Offset(1f, 2f))
}

private fun axis(near: Float, far: Float, inset: Float, room: Float, size: Float): Pair<Float, Float> {
    val at = minOf(far - inset, size - room)
    return if (at < near + inset && near + inset >= room) near + inset to -1f else maxOf(at, 0f) to 1f
}

private fun DrawScope.solid(path: Path, tint: Color) {
    drawPath(path, tint)
    val bounds = path.getBounds()
    fun edge(by: Float, color: Color) {
        translate(by, by) {
            clipPath(path, ClipOp.Difference) {
                drawRect(color, bounds.topLeft - Offset(by, by), bounds.size)
            }
        }
    }
    clipPath(path) {
        edge(1f, Color.White.copy(alpha = 0.24f))
        edge(-1f, Color.Black.copy(alpha = 0.2f))
    }
}

@Composable
internal fun CanvasPointer(
    target: Rect,
    area: IntSize,
    session: RuntimeSession? = null,
    clicks: Int = 0,
    pressed: Boolean = false,
    verified: Boolean = false,
    note: String? = null,
    color: Color? = null,
    name: String? = session?.name
) {
    val unit = LocalDensity.current.density
    val width = area.width / unit
    val height = area.height / unit
    val bounds = Rect(0f, 0f, width, height)
    val agent = session != null
    val metrics = if (agent) PointerSize.AGENT else PointerSize.PERSON
    val colors = KodosiTheme.colors
    val still = reducedMotion() || colors.paper
    val rect by animateRectAsState(target, if (still || target.isEmpty) snap() else snappy(), label = "target")
    val part = Rect(rect.topLeft / unit, rect.size / unit).intersect(bounds)
    if (part.width < 0 || part.height < 0) return
    val tint = when {
        colors.paper -> colors.ink
        session != null && !session.dosi -> session.agent.tint(session.programAccount)
        else -> color ?: LightColors.accent
    }
    var released by remember { mutableIntStateOf(0) }
    val contact = !still && clicks != 0 && released != clicks
    LaunchedEffect(clicks) {
        if (contact) {
            delay(160)
            released = clicks
        }
    }
    val (x, dx) = axis(part.left, part.right, minOf(16f, part.width * 0.25f), 28 * metrics.scale, width)
    val (y, dy) = axis(part.top, part.bottom, minOf(12f, part.height * 0.3f), 47 * metrics.scale, height)
    val exact = contact || (pressed && !still) || part.isEmpty
    val reach by animateFloatAsState(if (exact) 0f else 1f, if (still) snap() else snappy(), label = "pointer tip")
    val pressure by animateFloatAsState(if (contact) 1f else 0f, if (still) snap() else snappy(), label = "press")
    val arrow = remember(metrics, dx, dy) {
        Path().apply {
            addPath(outline(ARROW))
            transform(Matrix().apply { scale(dx * metrics.scale, dy * metrics.scale) })
        }
    }
    val gap = remember(arrow) {
        val stroke = Paint().apply {
            style = Paint.Style.FILL_AND_STROKE
            strokeWidth = 4f
        }
        Path().apply { stroke.getFillPath(arrow.asAndroidPath(), asAndroidPath()) }
    }
    val logo = session?.agent?.glyph()?.takeUnless { session.dosi }?.let { painterResource(it) }
    val text = rememberTextMeasurer()
    val constraints = Constraints(maxWidth = (minOf(160f, width - 32f).coerceAtLeast(0f) * unit).roundToInt())
    val title = name?.let {
        text.measure(
            it,
            KodosiType.caption.copy(fontSize = metrics.font.sp, fontWeight = FontWeight.SemiBold),
            overflow = TextOverflow.Ellipsis,
            maxLines = 1,
            constraints = constraints
        )
    }
    val detail = note?.takeIf { agent }?.let {
        text.measure(
            it,
            KodosiType.caption.copy(fontSize = 11.5.sp, lineHeight = 15.sp),
            overflow = TextOverflow.Ellipsis,
            maxLines = 3,
            constraints = constraints
        )
    }
    Canvas(Modifier.fillMaxSize().clearAndSetSemantics {}) {
        val tip = part.center + (Offset(x, y) - part.center) * reach
        val push = Offset(0.8f, 1.7f) * pressure
        val hand = tip + push
        val line = metrics.line
        val start = metrics.start
        val label = title?.let {
            val w = maxOf(it.size.width / unit + if (verified) 14 else 0, (detail?.size?.width ?: 0) / unit)
            val h = line + if (detail == null) 0f else detail.size.height / unit + 3f
            val wide = w + start + metrics.end
            var left = tip.x + dx * metrics.beside.x - if (dx < 0) wide else 0f
            var top = tip.y + dy * metrics.beside.y - if (dy < 0) h else 0f
            if (left < 4 || left + wide > width - 4) {
                left = tip.x + dx * metrics.below.x - if (dx > 0) wide else 0f
                top = tip.y + dy * metrics.below.y - if (dy < 0) h else 0f
            }
            Rect(Offset(maxOf(4f, minOf(left, width - wide - 4)), maxOf(4f, minOf(top, height - h - 4))), Size(wide, h))
        }
        scale(unit, Offset.Zero) {
            if (!part.isEmpty) {
                val box = part.inflate(5.25f).intersect(bounds.deflate(2f))
                val corner = CornerRadius(minOf(20f, box.minDimension * 0.36f))
                val border = Stroke(2.5f)
                translate(hand.x, hand.y) {
                    clipPath(gap, ClipOp.Difference) {
                        val origin = box.topLeft - hand
                        if (!colors.paper) {
                            drawRoundRect(shadow, origin + Offset(0.8f, 1.6f), box.size, corner, style = border)
                        }
                        scale(1 - 0.015f * pressure, box.center - hand) {
                            drawRoundRect(tint, origin, box.size, corner, style = border)
                        }
                    }
                }
            }
            if (!colors.paper) {
                translate(tip.x + metrics.arrowShadow.x, tip.y + metrics.arrowShadow.y) {
                    drawPath(arrow, shadow)
                }
            }
            if (label != null) {
                val tag = Path().apply { addRoundRect(RoundRect(label, CornerRadius(line / 2))) }
                if (!colors.paper) {
                    translate(metrics.nameShadow.x, metrics.nameShadow.y) { drawPath(tag, shadow) }
                }
                solid(tag, tint)
                clipPath(tag) {
                    translate(tip.x + 1.5f, tip.y + 2.9f) { drawPath(arrow, Color.Black, alpha = 0.32f) }
                }
                if (verified) {
                    translate(label.left + start + title.size.width / unit + 4, label.top + 6) {
                        scale(10f / 24, Offset.Zero) { drawPath(outline(AppSymbol.CHECK.line), Color.White) }
                    }
                }
            }
            translate(hand.x, hand.y) { solid(arrow, tint) }
        }
        if (label != null) {
            val origin = (label.topLeft + Offset(start, 0f)) * unit
            drawText(title, Color.White, origin + Offset(0f, (line * unit - title.size.height) / 2))
            if (detail != null) drawText(detail, Color.White, origin + Offset(0f, line * unit))
        }
        if (agent) {
            val center = (hand + Offset(dx * 9.7f, dy * 14.9f)) * unit
            translate(center.x - 6.25f * unit, center.y - 6.25f * unit) {
                if (logo != null) {
                    with(logo) { draw(Size(12.5f, 12.5f) * unit, colorFilter = ColorFilter.tint(Color.White)) }
                } else if (session.dosi) {
                    drawOval(Color.White, Offset(1.7f, 3.35f) * unit, Size(3.7f, 5.8f) * unit)
                    drawOval(Color.White, Offset(7.1f, 3.35f) * unit, Size(3.7f, 5.8f) * unit)
                } else {
                    scale(12.5f * unit / 24, Offset.Zero) { drawPath(outline(AppSymbol.PROMPT.line), Color.White) }
                }
            }
        }
    }
}
