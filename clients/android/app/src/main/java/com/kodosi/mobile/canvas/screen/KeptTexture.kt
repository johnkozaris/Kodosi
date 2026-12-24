package com.kodosi.mobile.canvas.screen

import android.graphics.SurfaceTexture
import android.view.Surface
import com.kodosi.mobile.canvas.video.VideoPipes

/** The texture with the newest picture of a screen. It outlives its view for a while, so the next one shows it at once. */
internal class KeptTexture(private val feed: ScreenFeed, private val pipes: VideoPipes) {
    private var texture: SurfaceTexture? = null
    private var output: Surface? = null

    /** A view shows it. */
    private var viewed = false
    private var closed = false

    /** The picture of the last view, for a new one. */
    fun take(): SurfaceTexture? = texture?.takeUnless { viewed }?.also { viewed = true }

    fun made(made: SurfaceTexture, width: Int, height: Int, density: Float) {
        if (texture === made) {
            viewed = true
            feed.resize(width, height, density)
            return
        }
        if (!viewed) free()
        output?.let { previous -> feed.detachAsync(previous, previous::release) }
        texture = made
        viewed = true
        output = Surface(made).also { feed.surface(it, width, height, density) }
    }

    fun updated(shown: SurfaceTexture) {
        if (shown === texture && viewed) feed.presented(shown.timestamp)
    }

    fun left(left: SurfaceTexture) {
        if (left !== texture) {
            pipes.execute { left.release() }
            return
        }
        viewed = false
        if (closed) free() else pipes.keepPreview(feed)
    }

    fun freeUnviewed() {
        if (!viewed) free()
    }

    /** The view that shows it now is the last one. */
    fun close() {
        closed = true
    }

    private fun free() {
        val kept = texture ?: return
        texture = null
        val last = checkNotNull(output)
        output = null
        feed.detachAsync(last) {
            last.release()
            kept.release()
        }
    }
}
