package com.kodosi.mobile.canvas.markup

import android.graphics.Bitmap
import androidx.annotation.StringRes
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.neverEqualPolicy
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import com.kodosi.mobile.R
import kotlin.math.hypot

/** A pen for a picture. Its width is a part of the picture's diagonal, so that a stroke looks alike on every size. */
internal enum class MarkupPen(
    @StringRes val title: Int,
    val color: Color,
    val opacity: Float = 1f,
    val width: Float = 0.0065f
) {
    RED(R.string.pen_red, Color(0xFFE03E3E)),
    BLUE(R.string.pen_blue, Color(0xFF2563EB)),
    INK(R.string.pen_ink, Color(0xFF17171B)),
    HIGHLIGHT(R.string.pen_highlight, Color(0xFFFACC15), opacity = 0.42f, width = 0.028f)
}

/** What a person draws in one go, in the pixels of the picture and not of the screen. */
@Stable
internal class MarkupStroke(private val pen: MarkupPen, start: Offset, picture: Size) {
    private val style = Stroke(
        maxOf(2f, hypot(picture.width, picture.height) * pen.width),
        cap = StrokeCap.Round,
        join = StrokeJoin.Round
    )
    private var last = start

    /** It grows in place. Setting it again says that it did. */
    private var path by mutableStateOf(
        Path().apply {
            moveTo(start.x, start.y)
            // A tap leaves a dot, which needs a line of some length.
            lineTo(start.x + 0.5f, start.y)
        },
        neverEqualPolicy()
    )

    fun follow(next: Offset) {
        val middle = (last + next) / 2f
        path = path.apply { quadraticTo(last.x, last.y, middle.x, middle.y) }
        last = next
    }

    fun end() {
        path = path.apply { lineTo(last.x, last.y) }
    }

    fun draw(on: DrawScope) = on.drawPath(path, pen.color, pen.opacity, style)
}

/** Draws the strokes on their picture, on the screen and in the file for the agent. */
internal fun DrawScope.drawStrokes(strokes: List<MarkupStroke>) = strokes.forEach { it.draw(this) }

/** The picture with the strokes on it. */
internal fun Bitmap.marked(strokes: List<MarkupStroke>): Bitmap {
    val marked = copy(Bitmap.Config.ARGB_8888, true)
    val area = Size(width.toFloat(), height.toFloat())
    CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(marked.asImageBitmap()), area) {
        drawStrokes(strokes)
    }
    return marked
}
