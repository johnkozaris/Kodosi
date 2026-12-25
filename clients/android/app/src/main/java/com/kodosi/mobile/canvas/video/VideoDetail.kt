package com.kodosi.mobile.canvas.video

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BlendMode
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import androidx.compose.ui.unit.IntSize
import androidx.core.graphics.createBitmap
import com.kodosi.mobile.BuildConfig.KODOSI_DETAIL_CLEAR
import com.kodosi.mobile.BuildConfig.KODOSI_DETAIL_EXACT
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asExecutor

/** What changes in the exact pixels that lie over the video. */
internal sealed interface VideoPatch {
    /** The size of the picture that it belongs to. */
    val size: IntSize

    /** The [png] has the pixels of the [area]. Only these [parts] of it show, or all of it if there are none. */
    class Exact(override val size: IntSize, val area: Rect, val parts: List<Rect>, val png: ByteArray) : VideoPatch

    /** These [places] show the video again. */
    class Clear(override val size: IntSize, val places: List<Rect>) : VideoPatch

    /** So does the whole picture. */
    class Reset(override val size: IntSize) : VideoPatch

    companion object {
        fun of(kind: Int, size: IntSize, area: ShortArray, places: ShortArray, png: ByteArray): VideoPatch =
            when (kind) {
                KODOSI_DETAIL_EXACT -> Exact(size, area.places().single(), places.places(), png)
                KODOSI_DETAIL_CLEAR -> Clear(size, places.places())
                else -> Reset(size)
            }

        private fun ShortArray.places(): List<Rect> = List(this.size / 4) { index ->
            val (x, y, width, height) = List(4) { this[4 * index + it].toInt() }
            Rect(x, y, x + width, y + height)
        }
    }
}

// MediaCodec can hold the last few pictures indefinitely on a static page.
// Once it shows the right geometry, apply source updates in stream order
// without waiting for every refinement of the same picture to come out.
internal class VideoDetail(private val redraw: () -> Unit) {
    private var damage: VideoPatch? = null
    private var size = IntSize.Zero
    private var crop: FrameRegion? = null
    private var first = Long.MAX_VALUE
    private var shown = Long.MIN_VALUE
    private var marked = false
    private val pending = ArrayDeque<VideoPatch>()
    private var waiting = 0
    private var drawing = false
    private var pixels: Bitmap? = null
    private val clear = Paint().apply { blendMode = BlendMode.CLEAR }

    @Synchronized
    fun receive(patch: VideoPatch) {
        if (patch !is VideoPatch.Exact) {
            damage = patch
            return
        }
        if (!marked || patch.size != size) return
        if (pending.size >= MAX_TILES || waiting + patch.png.size > MAX_BYTES) return
        pending.addLast(patch)
        waiting += patch.png.size
        schedule()
    }

    @Synchronized
    fun takeDamage() = damage.also { damage = null }

    @Synchronized
    fun submitted(time: Long, frame: IntSize, damage: VideoPatch?, region: FrameRegion?) {
        if (size != frame || crop != region) {
            clearLayer()
            size = frame
            crop = region
            first = time
        }
        marked = damage?.size == frame
        if (!marked || damage !is VideoPatch.Clear) {
            clearLayer()
        } else if (damage.places.isNotEmpty() && (pending.isNotEmpty() || pixels != null)) {
            if (pending.size >= MAX_PENDING) {
                clearLayer()
            } else {
                pending.addLast(damage)
                schedule()
            }
        }
    }

    @Synchronized
    fun presented(time: Long) {
        shown = maxOf(shown, time)
        schedule()
    }

    @Synchronized
    fun reset() {
        damage = null
        size = IntSize.Zero
        crop = null
        first = Long.MAX_VALUE
        shown = Long.MIN_VALUE
        marked = false
        clearLayer()
    }

    private fun clearLayer() {
        pending.clear()
        waiting = 0
        if (pixels != null) {
            pixels = null
            redraw()
        }
    }

    @Synchronized
    fun draw(canvas: Canvas, area: RectF, paint: Paint) {
        pixels?.let { canvas.drawBitmap(it, null, area, paint) }
    }

    private fun next() = if (shown >= first) pending.firstOrNull() else null

    private fun schedule() {
        if (drawing || next() == null) return
        drawing = true
        worker.execute(::render)
    }

    private fun render() {
        while (true) {
            val patch = synchronized(this) {
                next() ?: run {
                    drawing = false
                    return
                }
            }
            val tile = (patch as? VideoPatch.Exact)?.decode()
            synchronized(this) {
                if (next() === patch) {
                    pending.removeFirst()
                    when (patch) {
                        is VideoPatch.Exact -> {
                            waiting -= patch.png.size
                            if (tile != null) apply(patch, tile)
                        }

                        is VideoPatch.Clear -> pixels?.let { bitmap ->
                            val canvas = Canvas(bitmap)
                            patch.places.forEach { canvas.drawRect(it, clear) }
                        }

                        is VideoPatch.Reset -> Unit
                    }
                    redraw()
                }
            }
        }
    }

    private fun VideoPatch.Exact.decode(): Bitmap? = BitmapFactory.decodeByteArray(png, 0, png.size)
        ?.takeIf { it.width == area.width() && it.height == area.height() }

    private fun apply(patch: VideoPatch.Exact, tile: Bitmap) {
        val bitmap = pixels ?: createBitmap(size.width, size.height).also { pixels = it }
        val canvas = Canvas(bitmap)
        if (patch.parts.isEmpty()) canvas.drawBitmap(tile, null, patch.area, null)
        for (part in patch.parts) {
            canvas.drawBitmap(tile, part, Rect(part).apply { offset(patch.area.left, patch.area.top) }, null)
        }
    }

    private companion object {
        const val MAX_TILES = 256
        const val MAX_PENDING = 512
        const val MAX_BYTES = 4 * 1024 * 1024
        val worker = Dispatchers.Default.asExecutor()
    }
}
