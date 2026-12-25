package com.kodosi.mobile.canvas

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.webkit.WebView
import androidx.compose.foundation.Canvas as ComposeCanvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.graphics.createBitmap
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import kotlin.math.hypot

internal enum class MarkupColor(val color: Color, val swatch: Color, val widthFraction: Float) {
    RED(Color(0xFFE03E3E), Color(0xFFE03E3E), 0.0065f),
    BLUE(Color(0xFF2563EB), Color(0xFF2563EB), 0.0065f),
    INK(Color(0xFF17171B), Color(0xFF17171B), 0.0065f),
    HIGHLIGHT(Color(0x6BFACC15), Color(0xFFFACC15), 0.028f)
}

internal data class MarkupStroke(
    val points: List<Offset>, // Normalized 0..1 relative to frozen bitmap dimensions
    val color: MarkupColor
)

internal fun captureWebViewBitmap(web: WebView): Bitmap? {
    val width = web.width
    val height = web.height
    if (width <= 0 || height <= 0) return null
    val scale = minOf(1f, 2048f / maxOf(width, height))
    val outW = maxOf(1, (width * scale).toInt())
    val outH = maxOf(1, (height * scale).toInt())
    return runCatching {
        createBitmap(outW, outH, Bitmap.Config.ARGB_8888).also { bitmap ->
            val canvas = Canvas(bitmap)
            canvas.scale(scale, scale)
            web.draw(canvas)
        }
    }.getOrNull()
}

internal fun compositeMarkup(base: Bitmap, strokes: List<MarkupStroke>): Bitmap {
    val out = base.copy(Bitmap.Config.ARGB_8888, true)
    val canvas = Canvas(out)
    val width = out.width.toFloat()
    val height = out.height.toFloat()
    val diag = hypot(width.toDouble(), height.toDouble()).toFloat()
    val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
    for (stroke in strokes) {
        if (stroke.points.isEmpty()) continue
        paint.color = stroke.color.color.toArgb()
        paint.strokeWidth = maxOf(2f, diag * stroke.color.widthFraction)
        val path = Path()
        val mapped = stroke.points.map { Offset(it.x * width, it.y * height) }
        if (mapped.size == 1) {
            path.moveTo(mapped[0].x, mapped[0].y)
            path.lineTo(mapped[0].x + 0.5f, mapped[0].y + 0.5f)
        } else {
            path.moveTo(mapped[0].x, mapped[0].y)
            for (i in 1 until mapped.size) {
                val prev = mapped[i - 1]
                val curr = mapped[i]
                path.quadTo(prev.x, prev.y, (prev.x + curr.x) / 2f, (prev.y + curr.y) / 2f)
            }
            path.lineTo(mapped.last().x, mapped.last().y)
        }
        canvas.drawPath(path, paint)
    }
    return out
}

/**
 * Inert frozen-frame markup overlay rendered over Canvas previews so stylus/touch strokes
 * cannot activate the underlying UI.
 */
@Composable
internal fun CanvasMarkupOverlay(
    frozen: Bitmap,
    title: String,
    sending: Boolean,
    onCancel: () -> Unit,
    onSend: (Bitmap, String) -> Unit
) {
    val colors = KodosiTheme.colors
    val imageBitmap = remember(frozen) { frozen.asImageBitmap() }
    val strokes = remember(frozen) { mutableStateListOf<MarkupStroke>() }
    var activePoints by remember(frozen) { mutableStateOf<List<Offset>>(emptyList()) }
    var chosenColor by remember { mutableStateOf(MarkupColor.RED) }
    val note = rememberTextFieldState()

    Column(
        Modifier.fillMaxSize()
            .background(colors.sheet)
            .imePadding()
            .pointerInput(Unit) {
                // Consume any stray touches on the backdrop so nothing leaks to live Canvas UI below.
                awaitPointerEventScope {
                    while (true) {
                        awaitPointerEvent().changes.forEach { it.consume() }
                    }
                }
            }
    ) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            KodosiTextButton(onClick = onCancel, enabled = !sending) {
                Text(stringResource(R.string.cancel))
            }
            Text(
                title,
                style = KodosiType.footnote,
                color = colors.inkMuted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f)
            )
            MarkupColor.entries.forEach { choice ->
                val selected = chosenColor == choice
                Box(
                    Modifier.size(28.dp)
                        .clip(CircleShape)
                        .clickable(enabled = !sending) { chosenColor = choice }
                        .padding(4.dp),
                    contentAlignment = Alignment.Center
                ) {
                    Box(
                        Modifier.fillMaxSize()
                            .clip(CircleShape)
                            .background(choice.swatch)
                            .then(
                                if (selected) {
                                    Modifier.border(2.dp, colors.ink, CircleShape)
                                } else {
                                    Modifier
                                }
                            )
                    )
                }
            }
            ActionIcon(
                AppSymbol.BACK,
                R.string.undo,
                { if (strokes.isNotEmpty()) strokes.removeAt(strokes.lastIndex) },
                enabled = strokes.isNotEmpty() && !sending
            )
            ActionIcon(
                AppSymbol.TRASH,
                R.string.clear,
                {
                    strokes.clear()
                    activePoints = emptyList()
                },
                enabled = strokes.isNotEmpty() && !sending
            )
        }

        BoxWithConstraints(
            Modifier.weight(1f).fillMaxWidth().background(colors.well.copy(alpha = 0.6f))
        ) {
            val containerW = constraints.maxWidth.toFloat()
            val containerH = constraints.maxHeight.toFloat()
            val imageRect = remember(frozen.width, frozen.height, containerW, containerH) {
                aspectFitRect(frozen.width.toFloat(), frozen.height.toFloat(), containerW, containerH)
            }
            Image(
                imageBitmap,
                title,
                Modifier.fillMaxSize(),
                contentScale = ContentScale.Fit
            )
            ComposeCanvas(
                Modifier.fillMaxSize().pointerInput(imageRect, chosenColor, sending) {
                    if (sending) return@pointerInput
                    detectDragGestures(
                        onDragStart = { start ->
                            val pt = normalizePoint(start, imageRect) ?: return@detectDragGestures
                            activePoints = listOf(pt)
                        },
                        onDrag = { change, _ ->
                            change.consume()
                            val pt = normalizePoint(change.position, imageRect) ?: return@detectDragGestures
                            activePoints = activePoints + pt
                        },
                        onDragEnd = {
                            if (activePoints.isNotEmpty()) {
                                strokes.add(MarkupStroke(activePoints, chosenColor))
                                activePoints = emptyList()
                            }
                        },
                        onDragCancel = {
                            activePoints = emptyList()
                        }
                    )
                }
            ) {
                val diag = hypot(imageRect.width.toDouble(), imageRect.height.toDouble()).toFloat()
                fun drawStroke(stroke: MarkupStroke) {
                    if (stroke.points.isEmpty()) return
                    val path = androidx.compose.ui.graphics.Path()
                    val mapped = stroke.points.map {
                        Offset(imageRect.left + it.x * imageRect.width, imageRect.top + it.y * imageRect.height)
                    }
                    if (mapped.size == 1) {
                        path.moveTo(mapped[0].x, mapped[0].y)
                        path.lineTo(mapped[0].x + 0.5f, mapped[0].y + 0.5f)
                    } else {
                        path.moveTo(mapped[0].x, mapped[0].y)
                        for (i in 1 until mapped.size) {
                            val prev = mapped[i - 1]
                            val curr = mapped[i]
                            path.quadraticTo(prev.x, prev.y, (prev.x + curr.x) / 2f, (prev.y + curr.y) / 2f)
                        }
                        path.lineTo(mapped.last().x, mapped.last().y)
                    }
                    drawPath(
                        path = path,
                        color = stroke.color.color,
                        style = Stroke(
                            width = maxOf(2f, diag * stroke.color.widthFraction),
                            cap = StrokeCap.Round,
                            join = StrokeJoin.Round
                        )
                    )
                }
                strokes.forEach(::drawStroke)
                if (activePoints.isNotEmpty()) {
                    drawStroke(MarkupStroke(activePoints, chosenColor))
                }
            }
        }

        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Box(
                Modifier.weight(1f)
                    .clip(RoundedCornerShape(Radius.md))
                    .background(colors.well)
                    .padding(horizontal = 12.dp, vertical = 10.dp)
            ) {
                if (note.text.isEmpty()) {
                    Text(
                        stringResource(R.string.markup_note_hint),
                        style = KodosiType.body,
                        color = colors.inkFaint
                    )
                }
                BasicTextField(
                    state = note,
                    enabled = !sending,
                    lineLimits = TextFieldLineLimits.SingleLine,
                    textStyle = KodosiType.body.copy(color = colors.ink),
                    cursorBrush = SolidColor(colors.accentStrong),
                    modifier = Modifier.fillMaxWidth()
                )
            }
            if (sending) {
                KodosiSpinner(Modifier.size(24.dp))
            } else {
                KodosiTextButton(
                    onClick = {
                        val composited = compositeMarkup(frozen, strokes.toList())
                        onSend(composited, note.text.toString().trim())
                    },
                    enabled = strokes.isNotEmpty() || note.text.isNotBlank()
                ) {
                    Text(stringResource(R.string.send_to_chat))
                }
            }
        }
    }
}

private fun aspectFitRect(imageW: Float, imageH: Float, containerW: Float, containerH: Float): Rect {
    if (imageW <= 0f || imageH <= 0f || containerW <= 0f || containerH <= 0f) {
        return Rect(Offset.Zero, Size(containerW, containerH))
    }
    val scale = minOf(containerW / imageW, containerH / imageH)
    val w = imageW * scale
    val h = imageH * scale
    val left = (containerW - w) / 2f
    val top = (containerH - h) / 2f
    return Rect(left, top, left + w, top + h)
}

private fun normalizePoint(offset: Offset, rect: Rect): Offset? {
    if (rect.width <= 0f || rect.height <= 0f) return null
    val nx = ((offset.x - rect.left) / rect.width).coerceIn(0f, 1f)
    val ny = ((offset.y - rect.top) / rect.height).coerceIn(0f, 1f)
    return Offset(nx, ny)
}
