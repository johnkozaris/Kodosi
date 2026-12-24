package com.kodosi.mobile.canvas.video

import androidx.compose.ui.geometry.Offset
import kotlin.math.nextDown

/** A part of a picture, in its pixels. */
data class FrameRegion(val x: Float, val y: Float, val width: Float, val height: Float)

/** Where a picture is in its view: its own size, and the part of it that shows. */
data class Placement(val sourceWidth: Float, val sourceHeight: Float, val look: FrameRegion) {
    fun fit(viewWidth: Float, viewHeight: Float): Float = minOf(viewWidth / look.width, viewHeight / look.height)

    fun translation(viewWidth: Float, viewHeight: Float): Offset =
        Offset((sourceWidth - look.width) / 2 - look.x, (sourceHeight - look.height) / 2 - look.y) *
            fit(viewWidth, viewHeight)

    internal fun trackpadPoint(
        pointer: Offset?,
        delta: Offset,
        viewWidth: Float,
        viewHeight: Float,
        panning: Boolean
    ): Offset? {
        val scale = fit(viewWidth, viewHeight)
        val left = maxOf(look.x, 0f)
        val top = maxOf(look.y, 0f)
        val right = minOf(look.x + look.width, sourceWidth)
        val bottom = minOf(look.y + look.height, sourceHeight)
        if (scale <= 0 || left >= right || top >= bottom) return null
        val start = pointer?.takeIf { it.x in left..<right && it.y in top..<bottom }
            ?: Offset((left + right) / 2, (top + bottom) / 2)

        fun limit(value: Float, low: Float, high: Float, extent: Float): Float =
            if (panning) value.coerceIn(0f, maxOf(0f, extent - 0.5f)) else value.coerceIn(low, maxOf(low, high - 0.5f))
        return Offset(
            limit(start.x + delta.x / scale, left, right, sourceWidth),
            limit(start.y + delta.y / scale, top, bottom, sourceHeight)
        )
    }

    fun viewPoint(point: Offset, viewWidth: Float, viewHeight: Float): Offset {
        val fit = fit(viewWidth, viewHeight)
        return Offset(
            (viewWidth - look.width * fit) / 2 + (point.x - look.x) * fit,
            (viewHeight - look.height * fit) / 2 + (point.y - look.y) * fit
        )
    }

    fun viewRect(region: FrameRegion, viewWidth: Float, viewHeight: Float): FrameRegion {
        val origin = viewPoint(Offset(region.x, region.y), viewWidth, viewHeight)
        val fit = fit(viewWidth, viewHeight)
        return FrameRegion(origin.x, origin.y, region.width * fit, region.height * fit)
    }

    fun sourcePoint(x: Float, y: Float, viewWidth: Float, viewHeight: Float, clamped: Boolean): Offset? {
        val fit = fit(viewWidth, viewHeight)
        if (fit <= 0 || sourceWidth <= 0 || sourceHeight <= 0) return null
        var sourceX = look.x + (x - (viewWidth - look.width * fit) / 2) / fit
        var sourceY = look.y + (y - (viewHeight - look.height * fit) / 2) / fit
        if (clamped) {
            sourceX = sourceX.coerceIn(0f, sourceWidth.nextDown())
            sourceY = sourceY.coerceIn(0f, sourceHeight.nextDown())
        }
        if (sourceX !in 0f..<sourceWidth || sourceY !in 0f..<sourceHeight) return null
        return Offset(sourceX, sourceY)
    }
}

/** How far a person zoomed into a picture, and what is in the middle then. */
internal data class VideoZoom(val scale: Float = 1f, private val center: Offset = Offset.Zero) {
    fun placement(width: Float, height: Float, viewWidth: Float, viewHeight: Float): Placement? {
        if (width <= 0 || height <= 0 || viewWidth <= 0 || viewHeight <= 0) return null
        if (scale == 1f) return Placement(width, height, FrameRegion(0f, 0f, width, height))
        val fit = minOf(viewWidth / width, viewHeight / height) * scale
        val w = minOf(viewWidth / fit, width)
        val h = minOf(viewHeight / fit, height)
        return Placement(
            width,
            height,
            FrameRegion((center.x - w / 2).coerceIn(0f, width - w), (center.y - h / 2).coerceIn(0f, height - h), w, h)
        )
    }

    fun following(point: Offset, delta: Offset, before: Placement): VideoZoom {
        val look = before.look
        val margin = minOf(look.width, look.height) / 20
        fun shift(position: Float, movement: Float, low: Float, high: Float, end: Float): Float = when {
            movement < 0 -> maxOf(-low, minOf(0f, position - margin - low))
            movement > 0 -> maxOf(0f, minOf(end - high, position + margin - high))
            else -> 0f
        }
        val dx = shift(point.x, delta.x, look.x, look.x + look.width, before.sourceWidth)
        val dy = shift(point.y, delta.y, look.y, look.y + look.height, before.sourceHeight)
        if (dx == 0f && dy == 0f) return this
        return VideoZoom(scale, Offset(look.x + look.width / 2 + dx, look.y + look.height / 2 + dy))
    }

    fun moved(
        before: Placement,
        viewWidth: Float,
        viewHeight: Float,
        from: Offset,
        to: Offset,
        factor: Float,
        maximum: Float
    ): VideoZoom {
        val next = (scale * factor).coerceIn(1f, maximum)
        if (next == 1f) return VideoZoom()
        val held = before.sourcePoint(from.x, from.y, viewWidth, viewHeight, clamped = true) ?: return this
        val fit = minOf(viewWidth / before.sourceWidth, viewHeight / before.sourceHeight) * next
        return VideoZoom(next, held - (to - Offset(viewWidth / 2, viewHeight / 2)) / fit)
    }
}
