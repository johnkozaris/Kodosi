package com.kodosi.mobile.canvas.video

import android.view.Surface
import androidx.compose.ui.unit.IntSize
import java.nio.ByteBuffer
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * The picture of a feed: what decodes it, the surface that it shows on, and whether it is the newest one. The engine hands
 * over pictures on a thread of its own. Everything else runs on the thread of the pipes.
 */
internal class VideoPicture(
    private val pipes: VideoPipes,
    private val textureBacked: Boolean,
    private val pace: () -> Long,
    /** Asks for the pictures from the start. */
    private val restart: () -> Unit,
    /** Another decoder works now, or none. */
    private val changed: () -> Unit
) {
    /** A picture shows, the newest one or an older one. */
    val visible: StateFlow<Boolean>
        field = MutableStateFlow(false)

    /** The newest one shows. */
    val live: StateFlow<Boolean>
        field = MutableStateFlow(false)
    val size: StateFlow<IntSize?>
        field = MutableStateFlow<IntSize?>(null)

    /** The part of the screen that it shows. */
    val region: StateFlow<FrameRegion?>
        field = MutableStateFlow<FrameRegion?>(null)

    /** This phone has nothing that decodes the stream. */
    val undecodable: StateFlow<Boolean>
        field = MutableStateFlow(false)

    /** The pipe that the pictures come from. */
    @Volatile
    var pipe: String? = null
        private set

    @Volatile
    private var surface: Surface? = null

    @Volatile
    private var decoder: VideoDecoder? = null

    /** A picture from before this time is not the newest one. */
    private var staleAt = Long.MIN_VALUE

    @Volatile
    var redrawDetail: (() -> Unit)? = null
    val detail: VideoDetail? get() = decoder?.detail
    val decodes: Boolean get() = decoder != null
    val liveOrUnstarted: Boolean get() = if (decodes) live.value else staleAt == Long.MIN_VALUE

    fun isOn(surface: Surface): Boolean = this.surface === surface && visible.value

    fun show(on: Surface?) {
        surface = on
        visible.value = false
        undecodable.value = false
        reset()
    }

    fun leave(surface: Surface) {
        if (this.surface === surface) show(on = null)
    }

    fun stream(from: String?) {
        pipe = from
        reset()
    }

    private fun reset() {
        val previous = decoder
        decoder = null
        live.value = false
        previous?.close()
        val surface = surface
        if (pipe != null && surface != null) {
            undecodable.value = false
            decoder = decoder(surface)
        }
        changed()
    }

    private fun decoder(surface: Surface) = VideoDecoder(
        surface,
        sized = { shown -> size.value = shown },
        rendered = { by ->
            pipes.execute {
                if (decoder === by) {
                    visible.value = true
                    live.value = true
                }
            }
        },
        refused = { by -> pipes.execute { if (decoder === by) refuse() } },
        lost = { by -> pipes.execute { if (decoder === by) restart() } },
        detail = VideoDetail { redrawDetail?.invoke() },
        heat = { pipes.heat },
        pace = pace,
        textureBacked = textureBacked
    )

    private fun refuse() {
        decoder?.close()
        decoder = null
        changed()
        live.value = false
        undecodable.value = true
    }

    /** False when the picture could not be decoded. [came] runs after it, unless something else shows by then. */
    fun frame(
        pipe: String,
        stream: VideoStream,
        key: Boolean,
        shows: FrameRegion?,
        bytes: ByteBuffer,
        came: () -> Unit
    ): Boolean {
        val decoder = decoder ?: return true
        if (this.pipe != pipe) return true
        val took = decoder.frame(bytes, key, stream, shows)
        pipes.execute {
            if (this.pipe != pipe || this.decoder !== decoder) return@execute
            came()
            if (took && (!textureBacked || !decoder.showed)) live.value = decoder.showed
        }
        return took
    }

    fun patch(pipe: String, patch: VideoPatch) {
        val decoder = decoder ?: return
        if (this.pipe == pipe) decoder.detail.receive(patch)
    }

    /** The texture shows the picture of this time now. */
    fun presented(timestamp: Long) {
        val current = decoder ?: return
        current.presented(timestamp) { crop ->
            region.value = crop
            pipes.execute {
                if (decoder !== current) return@execute
                visible.value = true
                live.value = timestamp / 1000 > staleAt
            }
        }
    }

    /** The picture is behind since [at], in microseconds. */
    fun stale(at: Long = System.nanoTime() / 1000) {
        staleAt = at
        live.value = false
    }

    fun fresh() {
        staleAt = Long.MIN_VALUE
        if (decoder?.showed == true && visible.value) live.value = true
        if (pipes.paced) decoder?.newest()
    }
}
