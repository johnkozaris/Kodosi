package com.kodosi.mobile.canvas.video

import android.media.MediaCodecList
import android.media.MediaFormat
import android.view.Surface
import androidx.compose.ui.unit.IntSize
import com.kodosi.mobile.canvas.files.DocumentLink
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.time.Duration.Companion.nanoseconds
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject

abstract class VideoFeed(
    protected val pipes: VideoPipes,
    internal val session: String,
    internal val part: String,
    scope: CoroutineScope,
    private val decoders: List<JsonObject>,
    textureBacked: Boolean = false
) : AutoCloseable {
    private val shown = VideoPicture(pipes, textureBacked, ::pace, ::restart, ::tellShows)
    val picture: StateFlow<Boolean> get() = shown.visible
    val live: StateFlow<Boolean> get() = shown.live
    val pictureSize: StateFlow<IntSize?> get() = shown.size
    val region: StateFlow<FrameRegion?> get() = shown.region
    val undecodable: StateFlow<Boolean> get() = shown.undecodable
    internal val detail: VideoDetail? get() = shown.detail
    internal var redrawDetail by shown::redrawDetail

    val failure: StateFlow<String?>
        field = MutableStateFlow<String?>(null)
    val touches: StateFlow<Long>
        field = MutableStateFlow(0L)

    val copies: SharedFlow<String>
        field = MutableSharedFlow<String>(extraBufferCapacity = 8)
    protected val work = CoroutineScope(scope.coroutineContext + pipes.dispatcher)
    private val link = pipes.link(this, part)
    private var joining: Job? = null
    private var active = false
    private var shared = true
    private var closed = false
    private val streaming get() = active && shared && !closed

    protected var watching = false
        private set

    private var pixels = IntSize.Zero
    private var density = 1f
    private var size: JsonObject? = null
    private var sent: JsonObject? = null
    private var settling: Job? = null
    private var holding = false

    @Volatile
    private var inputAt = 0L

    init {
        link.onNews = ::heard
        pipes.execute { pipes.follow(this) }
    }

    protected abstract fun take(message: JsonObject)

    protected open fun opened() = Unit

    protected fun execute(job: () -> Unit) = pipes.execute(job)

    fun surface(surface: Surface, width: Int, height: Int, density: Float) = pipes.execute {
        shown.show(surface)
        settle(width, height, density)
        restart()
    }

    fun detach(leaving: Surface) {
        val detached = CountDownLatch(1)
        detachAsync(leaving, detached::countDown)
        detached.await(DETACH_MS, TimeUnit.MILLISECONDS)
    }

    fun detachAsync(leaving: Surface, onDetached: () -> Unit = {}) = pipes.execute {
        try {
            shown.leave(leaving)
        } finally {
            onDetached()
        }
    }

    private fun pace(): Long = when {
        !pipes.paced -> 0L
        System.nanoTime() - inputAt < WORKING_NANOS -> WORKING_PACE_NANOS
        else -> WATCHING_PACE_NANOS
    }

    protected fun <T> pointers(initial: T) =
        RemotePointers(initial, work, { pipes.paced }, WORKING_PACE_NANOS.nanoseconds)

    protected fun stale() = shown.stale()

    internal fun presented(timestamp: Long) = shown.presented(timestamp)

    internal fun shows(surface: Surface) = shown.isOn(surface)

    internal open fun freeStill() = Unit

    fun resize(width: Int, height: Int, density: Float) = pipes.execute { settle(width, height, density) }

    private fun settle(width: Int, height: Int, density: Float) {
        if (width <= 0 || height <= 0) return
        pixels = IntSize(width, height)
        this.density = density
        size = fields(
            "width" to (width / density).toInt().coerceAtLeast(1),
            "height" to (height / density).toInt().coerceAtLeast(1),
            "scale" to pipes.scale(density)
        )
        settling?.cancel()
        if (shown.pipe != null && !watching) {
            watch()
            return
        }
        settling = work.launch {
            delay(SETTLE_MS)
            sendSize()
            settled(width, height)
        }
    }

    protected open fun settled(width: Int, height: Int) = Unit

    internal fun rescale() = settle(pixels.width, pixels.height, density)

    open fun show(on: Boolean) {
        if (on) pipes.takePreview(this)
        pipes.execute {
            if (active == on) return@execute
            active = on
            stream()
        }
    }

    fun share(on: Boolean) = pipes.execute {
        if (shared == on) return@execute
        shared = on
        stream()
    }

    private fun stream() {
        if (streaming) {
            join()
        } else {
            disconnect()
            joining?.cancel()
            link.detach()
        }
    }

    private fun disconnect() {
        watching = false
        holding = false
        settling?.cancel()
        disconnected()
        shown.stream(from = null)
    }

    protected open fun disconnected() = Unit

    fun retry() = pipes.execute {
        failure.value = null
        disconnect()
        link.detach()
        join()
    }

    internal fun chosen() {
        if (watching) watch()
    }

    protected val liveOrUnstarted: Boolean get() = shown.liveOrUnstarted

    protected open val takesInput: Boolean get() = liveOrUnstarted

    protected open val takesWords: Boolean get() = takesInput

    protected open val writer: Long? get() = null

    fun input(value: JsonObject) {
        val generation = writer
        if (part == WINDOW_PIPE && generation == null) return
        pipes.execute { sendInput(value, generation) }
    }

    private fun sendInput(value: JsonObject, generation: Long?) {
        if (generation != writer) return
        val kind = value.string("kind")
        val action = value.string("action")
        // The picture can stop in the middle of a drag. The button must still come up.
        val taken = when (kind) {
            "mouse" -> action == "release" || takesInput
            "key" -> action == "up" || takesWords
            "text" -> takesWords
            else -> true
        }
        if (!taken) return
        inputAt = System.nanoTime()
        pipes.wake(this)
        post(
            if (generation == null) {
                fields("type" to "input", "input" to value)
            } else {
                fields("type" to "windowInput", "generation" to generation, "input" to value)
            },
            motion = kind == "mouse" && (action == "move" || action == "wheel")
        )
        if (kind == "cancelInput") holding = false
        if (kind == "mouse") {
            when (action) {
                "move" -> if (value.string("button") == "none") return
                "press" -> holding = true
                "release" -> holding = false
            }
        }
        touches.value++
        sendSize()
    }

    private fun sendSize() {
        val size = size ?: return
        if (holding || !watching || size == sent) return
        sent = size
        post(fields("type" to "size", "size" to size))
    }

    private fun join() {
        joining?.cancel()
        if (!streaming) return
        joining = work.launch {
            try {
                link.open()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                failure.value = error.message
            }
        }
    }

    private fun heard(news: DocumentLink.News) {
        if (!streaming) return
        when (news) {
            DocumentLink.News.Open -> {
                failure.value = null
                shown.stream(from = link.pipe)
                opened()
                watch()
            }

            is DocumentLink.News.Lost -> {
                disconnect()
                failure.value = news.reason
            }

            is DocumentLink.News.Closed -> disconnect()
        }
    }

    private fun watch() {
        val size = size ?: return
        sent = size
        watching = true
        val request = fields(
            "type" to "watch",
            "size" to size,
            "decoders" to decoders,
            "anchors" to true,
            "opened" to pipes.takeChoice(this)
        )
        post(watchRequest(request))
        watched()
    }

    protected open fun watchRequest(request: JsonObject): JsonObject = request

    protected open fun watched() = Unit

    internal fun detail(pipe: String, patch: VideoPatch) = shown.patch(pipe, patch)

    internal fun frame(
        pipe: String,
        stream: VideoStream,
        key: Boolean,
        shows: FrameRegion?,
        bytes: ByteBuffer
    ): Boolean = shown.frame(pipe, stream, key, shows, bytes) { pipes.wake(this) }

    internal fun message(pipe: String, json: ByteArray) {
        val message = runCatching { RuntimeJson.parseToJsonElement(json.decodeToString()) as? JsonObject }.getOrNull()
            ?: return
        execute {
            if (shown.pipe != pipe) return@execute
            message.string("copied")?.let(copies::tryEmit)
            take(message)
        }
    }

    internal fun stale(pipe: String, stale: Boolean) {
        val at = System.nanoTime() / 1000
        execute {
            if (shown.pipe != pipe) return@execute
            if (stale) shown.stale(at) else shown.fresh()
        }
    }

    private fun tellShows() {
        pipes.shows(this, active && shown.decodes)
    }

    protected fun restart() {
        if (shown.decodes) link.pipe?.let(pipes::restart)
    }

    protected fun post(value: JsonObject, motion: Boolean = false) {
        if (active) link.send(byteArrayOf(0) + value.toString().encodeToByteArray(), motion)
    }

    override fun close() = pipes.execute {
        closed = true
        active = false
        disconnect()
        shown.show(on = null)
        pipes.unfollow(this)
        joining?.cancel()
        link.close()
    }

    private companion object {
        const val SETTLE_MS = 250L
        const val DETACH_MS = 1000L
        const val WORKING_NANOS = 2_000_000_000L
        const val WORKING_PACE_NANOS = 333_000_000L
        const val WATCHING_PACE_NANOS = 1_000_000_000L
    }
}

internal fun deviceDecoders(codec: VideoCodec, size: IntSize): List<String> {
    val type = codec.mime
    val format = MediaFormat.createVideoFormat(type, size.width, size.height)
    return MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
        .filter { !it.isEncoder && !it.isAlias && type in it.supportedTypes }
        .sortedWith(compareBy({ !it.getCapabilitiesForType(type).isFormatSupported(format) }, { it.isSoftwareOnly }))
        .map { it.name }
}
