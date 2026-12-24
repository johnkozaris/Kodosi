package com.kodosi.mobile.canvas.screen

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.SurfaceTexture
import android.view.TextureView
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.IntSize
import com.kodosi.mobile.canvas.video.FrameRegion
import com.kodosi.mobile.canvas.video.Placement
import com.kodosi.mobile.canvas.video.StreamInput
import com.kodosi.mobile.canvas.video.canPaste
import com.kodosi.mobile.canvas.video.copiedText

internal val RESTING = ColorMatrix().apply {
    setSaturation(0.55f)
    postConcat(ColorMatrix().apply { setScale(0.5f, 0.5f, 0.5f, 1f) })
}

@SuppressLint("ViewConstructor")
internal class ScreenSurface(context: Context, private val feed: ScreenFeed) :
    StreamInput(context, feed),
    TextureView.SurfaceTextureListener {
    private val video = TextureView(context).also {
        addView(it, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        it.surfaceTextureListener = this
        feed.texture.take()?.let(it::setSurfaceTexture)
    }
    private val committed = Runnable { video.surfaceTexture?.let(feed.texture::updated) }
    private var resting = false
    private var placement: Placement? = null
    private var region: FrameRegion? = null
    private var pictureSize: IntSize? = null

    fun place(placement: Placement?, region: FrameRegion?, pictureSize: IntSize?) {
        if (this.placement == placement && this.region == region && this.pictureSize == pictureSize) return
        this.placement = placement
        this.region = region
        this.pictureSize = pictureSize
        place()
    }

    private fun place() {
        if (width <= 0 || height <= 0) return
        val viewWidth = width.toFloat()
        val viewHeight = height.toFloat()
        val placement = placement
        val shown = if (placement != null) {
            placement.viewRect(
                region ?: FrameRegion(0f, 0f, placement.sourceWidth, placement.sourceHeight),
                viewWidth,
                viewHeight
            )
        } else {
            val picture = pictureSize ?: return
            val fit = minOf(viewWidth / picture.width, viewHeight / picture.height)
            FrameRegion(
                (viewWidth - picture.width * fit) / 2,
                (viewHeight - picture.height * fit) / 2,
                picture.width * fit,
                picture.height * fit
            )
        }
        video.setTransform(
            Matrix().apply {
                setScale(shown.width / viewWidth, shown.height / viewHeight)
                postTranslate(shown.x, shown.y)
            }
        )
        placeDetail(shown.x, shown.y, shown.width, shown.height)
    }

    fun rest(on: Boolean) {
        if (resting == on) return
        resting = on
        detailPaint.colorFilter = if (on) ColorMatrixColorFilter(RESTING) else null
        video.setLayerPaint(if (on) Paint(detailPaint) else null)
        invalidate()
    }

    override fun placement() = feed.placement(width.toFloat(), height.toFloat())

    private val rested = Runnable { clearAim() }

    override val hovers: Boolean get() = feed.run == null || feed.control.value

    override fun pointed(point: Offset, pressed: Boolean) {
        if (feed.run == null) return
        feed.aiming.value = point
        if (pressed) feed.windowClicks.value++
    }

    override fun aim(delta: Offset): Offset? {
        if (!trackpad) return null
        val location = feed.trackpadPoint(delta, width.toFloat(), height.toFloat()) ?: return null
        if (delta != Offset.Zero) settleAim()
        return location
    }

    override fun settleAim() {
        removeCallbacks(rested)
        if (!dragging && feed.run == null) postDelayed(rested, 180L)
    }

    override fun clearAim() {
        removeCallbacks(rested)
        feed.aiming.value = null
    }

    override fun paste() {
        if (feed.run != null) return
        val text = context.copiedText()
        // Without words to send, the other computer pastes what it copied itself, such as a picture.
        if (text == null) {
            pasteThere()
        } else if (canPaste(text, pasteTooLarge)) {
            feed.paste(text)
        }
    }

    override fun move(from: Offset, to: Offset, factor: Float) =
        feed.move(from, to, factor, width.toFloat(), height.toFloat(), resources.displayMetrics.density)

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        place()
        super.onSizeChanged(w, h, oldw, oldh)
    }

    override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) =
        feed.texture.made(texture, this.width, this.height, resources.displayMetrics.density)

    override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) = Unit

    override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
        removeCallbacks(committed)
        feed.texture.left(texture)
        return false
    }

    override fun onSurfaceTextureUpdated(texture: SurfaceTexture) {
        feed.texture.updated(texture)
        // RenderThread may latch the new timestamp after this callback. A
        // static screen need not produce another frame to reveal it.
        postOnAnimation(committed)
    }
}
