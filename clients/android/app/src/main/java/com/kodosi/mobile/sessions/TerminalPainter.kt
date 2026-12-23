package com.kodosi.mobile.sessions

import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.ColorSpace
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.RenderNode
import androidx.core.graphics.withTranslation
import com.kodosi.mobile.R
import kotlin.math.abs
import kotlin.math.cbrt
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt

/** Draws the frames of a terminal. A row is recorded once and drawn again until it changes. */
internal class TerminalPainter(private val resources: Resources) {
    private val regular = resources.getFont(R.font.jetbrains_mono_regular)
    private val bold = resources.getFont(R.font.jetbrains_mono_bold)
    private val italic = resources.getFont(R.font.jetbrains_mono_italic)
    private val boldItalic = resources.getFont(R.font.jetbrains_mono_bold_italic)
    private val text = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = FONT_SIZE_DP * resources.displayMetrics.density
    }
    private val fill = Paint()
    private val line = max(1, (resources.displayMetrics.density).toInt())
    private val run = StringBuilder()
    private val picture = RectF()
    private val backgrounds = RowNodes("terminal backgrounds", ::drawBackgrounds)
    private val texts = RowNodes("terminal text", ::drawText)
    private var paper: PaperInk? = null
    private var baseline = 0f
    var cellWidth = 0
        private set
    var cellHeight = 0
        private set

    init {
        measure()
    }

    private fun measure() {
        text.typeface = regular
        text.letterSpacing = 0f
        cellWidth = ceil(text.measureText("M")).toInt()
        cellHeight = ceil(text.fontMetrics.descent - text.fontMetrics.ascent).toInt()
        baseline = -text.fontMetrics.ascent
        text.letterSpacing = (cellWidth - text.measureText("M")) / text.textSize
    }

    /** False when the letters already have this size. */
    fun fontSize(dp: Float): Boolean {
        val pixels = dp * resources.displayMetrics.density
        if (text.textSize == pixels) return false
        text.textSize = pixels
        measure()
        forget()
        return true
    }

    /** Draws for an e-paper display. False when it already does, or does not. */
    fun onPaper(on: Boolean): Boolean {
        if (on == (paper != null)) return false
        paper = if (on) PaperInk() else null
        forget()
        return true
    }

    private fun forget() {
        backgrounds.forget()
        texts.forget()
    }

    fun discard() {
        backgrounds.discard()
        texts.discard()
    }

    fun draw(canvas: Canvas, frame: TerminalFrame, height: Int, focused: Boolean) {
        canvas.drawColor(if (paper != null) PaperInk.PAPER else frame.background)
        canvas.withTranslation(0f, -top(frame, height).toFloat()) {
            pictures(this, frame, 0)
            backgrounds.draw(this, frame, cellWidth, cellHeight)
            pictures(this, frame, 1)
            texts.draw(this, frame, cellWidth, cellHeight)
            pictures(this, frame, 2)
            drawCursor(this, frame, focused)
        }
    }

    private fun pictures(canvas: Canvas, frame: TerminalFrame, layer: Int) {
        for (image in frame.images) {
            if (image.layer != layer) continue
            image.place(picture, cellWidth, cellHeight)
            canvas.drawBitmap(image.bitmap, image.source, picture, null)
        }
    }

    /** How far a frame that is higher than the view is pushed up, so that its cursor shows. */
    fun top(frame: TerminalFrame, height: Int): Int {
        val hidden = max(0, frame.rows * cellHeight - height)
        val cursorTop = frame.cursor.row * cellHeight
        if (!frame.cursor.visible || cursorTop >= hidden) return hidden
        return min(hidden, max(0, cursorTop + cellHeight - height))
    }

    private fun drawBackgrounds(canvas: Canvas, frame: TerminalFrame, row: Int, y: Float) {
        var column = 0
        while (column < frame.cols) {
            val color = background(frame, column, row)
            var end = column + 1
            while (end < frame.cols && background(frame, end, row) == color) end++
            if (color != 0) {
                fill.color = color
                canvas.drawRect((column * cellWidth).toFloat(), y, (end * cellWidth).toFloat(), y + cellHeight, fill)
            }

            column = end
        }
    }

    private fun drawText(canvas: Canvas, frame: TerminalFrame, row: Int, top: Float) {
        val y = top + baseline
        var column = 0
        while (column < frame.cols) {
            val width = frame.width(column, row)
            val content = frame.text(column, row)
            if (content == null || width == 0) {
                column++
                continue
            }
            val color = foreground(frame, column, row)
            val style = frame.style(column, row)
            run.setLength(0)
            run.append(content)
            var end = column + 1
            if (width == 1) {
                while (end < frame.cols && frame.width(end, row) == 1 && foreground(frame, end, row) == color &&
                    frame.style(end, row) == style
                ) {
                    run.append(frame.text(end, row) ?: " ")
                    end++
                }
            } else {
                end = column + width
            }
            paint(color, style)
            val x = (column * cellWidth).toFloat()
            val span = ((end - column) * cellWidth).toFloat()
            val left = if (width == 1) x else x + max(0f, (span - text.measureText(run, 0, run.length)) / 2)
            canvas.drawText(run, 0, run.length, left, y, text)
            decorate(canvas, style, x, span, top)
            column = end
        }
    }

    private fun background(frame: TerminalFrame, column: Int, row: Int): Int {
        val color = frame.background(column, row)
        return paper?.background(color, frame.reversed(column, row)) ?: color
    }

    private fun foreground(frame: TerminalFrame, column: Int, row: Int): Int {
        val color = frame.foreground(column, row)
        return paper?.text(color, frame.reversed(column, row)) ?: color
    }

    private fun paint(color: Int, style: Int) {
        val isBold = style and TerminalFrame.Style.BOLD != 0
        val isItalic = style and TerminalFrame.Style.ITALIC != 0
        text.typeface = when {
            isBold && isItalic -> boldItalic
            isBold -> bold
            isItalic -> italic
            else -> regular
        }
        text.color = color
    }

    private fun decorate(canvas: Canvas, style: Int, x: Float, width: Float, top: Float) {
        fill.color = text.color
        if (style and TerminalFrame.Style.UNDERLINE != 0) {
            val y = top + baseline + line * 2
            canvas.drawRect(x, y, x + width, y + line, fill)
        }
        if (style and TerminalFrame.Style.STRIKETHROUGH != 0) {
            val y = top + cellHeight / 2f
            canvas.drawRect(x, y, x + width, y + line, fill)
        }
        if (style and TerminalFrame.Style.OVERLINE != 0) {
            canvas.drawRect(x, top, x + width, top + line, fill)
        }
    }

    private fun drawCursor(canvas: Canvas, frame: TerminalFrame, focused: Boolean) {
        val cursor = frame.cursor
        if (!cursor.visible || cursor.column >= frame.cols || cursor.row >= frame.rows) return
        val column = if (cursor.wideTail && cursor.column > 0) cursor.column - 1 else cursor.column
        val wide = frame.width(column, cursor.row) == 2
        val left = (column * cellWidth).toFloat()
        val top = (cursor.row * cellHeight).toFloat()
        val right = left + cellWidth * if (wide) 2 else 1
        val bottom = top + cellHeight
        fill.color = if (paper != null) PaperInk.INK else frame.cursorColor
        val style = if (focused) cursor.style else TerminalFrame.CursorStyle.HOLLOW
        when (style) {
            TerminalFrame.CursorStyle.BLOCK -> {
                canvas.drawRect(left, top, right, bottom, fill)
                val content = frame.text(column, cursor.row) ?: return
                paint(if (paper != null) PaperInk.PAPER else frame.background, frame.style(column, cursor.row))
                val glyph = if (wide) left + max(0f, (right - left - text.measureText(content)) / 2) else left
                canvas.drawText(content, glyph, top + baseline, text)
            }

            TerminalFrame.CursorStyle.BAR -> canvas.drawRect(left, top, left + line * 2, bottom, fill)

            TerminalFrame.CursorStyle.UNDERLINE -> canvas.drawRect(left, bottom - line * 2, right, bottom, fill)

            TerminalFrame.CursorStyle.HOLLOW -> {
                fill.style = Paint.Style.STROKE
                fill.strokeWidth = line.toFloat()
                canvas.drawRect(left + line / 2f, top + line / 2f, right - line / 2f, bottom - line / 2f, fill)
                fill.style = Paint.Style.FILL
            }
        }
    }

    private class RowNodes(private val name: String, private val row: (Canvas, TerminalFrame, Int, Float) -> Unit) {
        private var nodes = arrayOfNulls<RenderNode>(0)
        private var versions = LongArray(0)

        fun draw(canvas: Canvas, frame: TerminalFrame, cellWidth: Int, cellHeight: Int) {
            if (!canvas.isHardwareAccelerated) {
                for (at in 0 until frame.rows) row(canvas, frame, at, (at * cellHeight).toFloat())
                return
            }
            if (nodes.size != frame.rows) {
                discard()
                nodes = arrayOfNulls(frame.rows)
                versions = LongArray(frame.rows)
            }
            for (at in 0 until frame.rows) {
                val node = nodes[at] ?: RenderNode(name).also {
                    it.setClipToBounds(false)
                    nodes[at] = it
                }
                if (versions[at] != frame.version(at) || !node.hasDisplayList()) {
                    node.setPosition(0, at * cellHeight, frame.cols * cellWidth, (at + 1) * cellHeight)
                    val recording = node.beginRecording()
                    try {
                        row(recording, frame, at, 0f)
                    } finally {
                        node.endRecording()
                    }
                    versions[at] = frame.version(at)
                }
                canvas.drawRenderNode(node)
            }
        }

        fun forget() = versions.fill(0)

        fun discard() {
            nodes.forEach { it?.discardDisplayList() }
            forget()
        }
    }

    private companion object {
        const val FONT_SIZE_DP = 12f
    }
}

internal class PaperInk {
    private val texts = HashMap<Int, Int>()
    private val backgrounds = HashMap<Int, Int>()

    fun text(color: Int, reversed: Boolean): Int = when {
        reversed -> PAPER

        color ushr 24 != 0xFF -> gray(LIGHTEST_TEXT)

        else -> remembered(texts, color) {
            val polarity = abs(lightness(it) - 50) / 50
            gray(LIGHTEST_TEXT - (polarity / INK_POLARITY * 4).roundToInt().coerceAtMost(4) * LEVEL)
        }
    }

    fun background(color: Int, reversed: Boolean): Int = when {
        reversed -> INK

        color == 0 -> 0

        else -> remembered(backgrounds, color) {
            val channels = listOf(it shr 16 and 0xFF, it shr 8 and 0xFF, it and 0xFF)
            val lightness = lightness(it)
            when {
                lightness >= 95 && channels.max() - channels.min() <= 16 -> PAPER
                lightness >= 75 -> WASH
                else -> SHADE
            }
        }
    }

    private fun remembered(known: HashMap<Int, Int>, color: Int, map: (Int) -> Int): Int {
        if (known.size >= REMEMBERED) known.clear()
        return known.getOrPut(color) { map(color) }
    }

    companion object {
        const val PAPER = 0xFFFFFFFF.toInt()
        const val INK = 0xFF111111.toInt()
        private const val WASH = 0xFFEEEEEE.toInt()
        private const val SHADE = 0xFFDDDDDD.toInt()
        private const val LEVEL = 0x11
        private const val LIGHTEST_TEXT = 0x55

        private const val INK_POLARITY = 0.75f
        private const val REMEMBERED = 4096

        private fun gray(level: Int): Int = (0xFF shl 24) or (level shl 16) or (level shl 8) or level

        private fun lightness(color: Int): Float {
            fun linear(channel: Int): Double {
                val value = channel / 255.0
                return if (value <= 0.04045) value / 12.92 else ((value + 0.055) / 1.055).pow(2.4)
            }
            val luminance = 0.2126 * linear(color shr 16 and 0xFF) + 0.7152 * linear(color shr 8 and 0xFF) +
                0.0722 * linear(color and 0xFF)
            val lightness = if (luminance > 216.0 / 24389) 116 * cbrt(luminance) - 16 else luminance * 24389 / 27
            return lightness.toFloat()
        }
    }
}

data class TerminalImage(
    val bitmap: Bitmap,
    val layer: Int,
    val z: Int,
    val column: Int,
    val row: Int,
    val offsetX: Int,
    val offsetY: Int,
    val width: Int,
    val height: Int,
    val source: Rect
) {
    fun place(destination: RectF, cellWidth: Int, cellHeight: Int) {
        val x = column.toFloat() * cellWidth + offsetX
        val y = row.toFloat() * cellHeight + offsetY
        destination.set(x, y, x + width, y + height)
    }

    companion object {
        fun decodePng(bytes: ByteArray): Bitmap? {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0 ||
                bounds.outWidth.toLong() * bounds.outHeight * 4 > 64 * 1024 * 1024
            ) {
                return null
            }
            return BitmapFactory.decodeByteArray(
                bytes,
                0,
                bytes.size,
                BitmapFactory.Options().apply {
                    inPreferredConfig = Bitmap.Config.ARGB_8888
                    inPreferredColorSpace = ColorSpace.get(ColorSpace.Named.SRGB)
                    inPremultiplied = false
                    inMutable = true
                    inScaled = false
                }
            )
        }
    }
}
