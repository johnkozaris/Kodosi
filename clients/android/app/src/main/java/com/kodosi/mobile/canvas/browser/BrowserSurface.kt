package com.kodosi.mobile.canvas.browser

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.view.PixelCopy
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.MutableState
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.IntSize
import com.kodosi.mobile.canvas.screen.VideoZoom
import com.kodosi.mobile.canvas.video.StreamInput
import com.kodosi.mobile.chat.shows

@SuppressLint("ViewConstructor")
internal class BrowserSurface(context: Context, private val feed: BrowserFeed) :
    StreamInput(context, feed),
    SurfaceHolder.Callback {
    private val video = SurfaceView(context).also {
        addView(it, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        it.holder.addCallback(this)
    }
    private var page = IntSize.Zero
    private var pictureSize: IntSize? = null
    private var zoom: MutableState<VideoZoom>? = null

    fun show(page: IntSize, picture: IntSize?, zoom: MutableState<VideoZoom>) {
        this.page = page
        pictureSize = picture
        this.zoom = zoom
        place()
    }

    override fun placement() =
        zoom?.value?.placement(page.width.toFloat(), page.height.toFloat(), width.toFloat(), height.toFloat())

    private fun place() {
        val shown = page.takeIf { it.width > 0 && it.height > 0 } ?: pictureSize ?: return
        if (shown.width <= 0 || shown.height <= 0 || width <= 0 || height <= 0) return
        val fit = minOf(width.toFloat() / shown.width, height.toFloat() / shown.height)
        val w = (shown.width * fit).toInt()
        val h = (shown.height * fit).toInt()
        if (video.layoutParams.width != w || video.layoutParams.height != h) {
            video.layoutParams = LayoutParams(w, h, android.view.Gravity.CENTER)
        }
        val offset = placement()?.translation(width.toFloat(), height.toFloat()) ?: Offset.Zero
        video.scaleX = zoom?.value?.scale ?: 1f
        video.scaleY = video.scaleX
        video.translationX = offset.x
        video.translationY = offset.y
        val scaledWidth = w * video.scaleX
        val scaledHeight = h * video.scaleY
        placeDetail(
            (width - w) / 2 + (w - scaledWidth) / 2 + offset.x,
            (height - h) / 2 + (h - scaledHeight) / 2 + offset.y,
            scaledWidth,
            scaledHeight
        )
    }

    override val forgetsPress: Boolean get() = true

    override fun move(from: Offset, to: Offset, factor: Float) {
        val zoom = zoom ?: return
        val before = placement() ?: return
        zoom.value = zoom.value.moved(before, width.toFloat(), height.toFloat(), from, to, factor, maximum = 4f)
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        place()
        super.onSizeChanged(w, h, oldw, oldh)
    }

    fun keepStill() {
        val surface = video.holder.surface ?: return
        if (!surface.isValid || !feed.shows(surface)) return
        val still = feed.beginStill(video.width, video.height) ?: return
        val requested = runCatching {
            PixelCopy.request(
                video,
                still,
                { copied -> feed.finishStill(still, copied == PixelCopy.SUCCESS) },
                Handler(Looper.getMainLooper())
            )
        }
        if (requested.isFailure) feed.finishStill(still, false)
    }

    override fun surfaceCreated(holder: SurfaceHolder) =
        feed.surface(holder.surface, width, height, resources.displayMetrics.density)
    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit
    override fun surfaceDestroyed(holder: SurfaceHolder) {
        keepStill()
        feed.detach(holder.surface)
    }
}
