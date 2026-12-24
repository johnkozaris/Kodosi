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
import kotlin.time.TimeMark
import kotlin.time.TimeSource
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

data class FrameRegion(val x: Float, val y: Float, val width: Float, val height: Float)

abstract class VideoFeed(
    protected val pipes: VideoPipes,
    internal val session: String,
    internal val part: String,
    scope: CoroutineScope,
    private val decoders: List<JsonObject>,
    private val textureBacked: Boolean = false
) : AutoCloseable {
    val picture: StateFlow<Boolean>
        field = MutableStateFlow(false)

    val live: StateFlow<Boolean>
        field = MutableStateFlow(false)
    val pictureSize: StateFlow<IntSize?>
        field = MutableStateFlow<IntSize?>(null)

    val region: StateFlow<FrameRegion?>
        field = MutableStateFlow<FrameRegion?>(null)

    val failure: StateFlow<String?>
        field = MutableStateFlow<String?>(null)
    val undecodable: StateFlow<Boolean>
        field = MutableStateFlow(false)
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

    @Volatile
    private var openPipe: String? = null

    protected var watching = false
        private set

    @Volatile
    private var surface: Surface? = null

    @Volatile
    private var decoder: VideoDecoder? = null

    @Volatile
    internal var redrawDetail: (() -> Unit)? = null
    internal val detail get() = decoder?.detail

    private var pixels = IntSize.Zero
    private var density = 1f
    private var size: JsonObject? = null
    private var sent: JsonObject? = null
    private var settling: Job? = null
    private var holding = false
    private var staleAt = Long.MIN_VALUE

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
        this.surface = surface
        picture.value = false
        undecodable.value = false
        resetDecoder()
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
            if (surface === leaving) {
                surface = null
                resetDecoder()
                picture.value = false
                undecodable.value = false
            }
        } finally {
            onDetached()
        }
    }

    private fun resetDecoder() {
        val previous = decoder
        decoder = null
        live.value = false
        previous?.close()
        val surface = surface
        if (openPipe != null && surface != null) {
            undecodable.value = false
            decoder = VideoDecoder(
                surface,
                sized = { shown -> pictureSize.value = shown },
                rendered = { shown ->
                    pipes.execute {
                        if (decoder === shown) {
                            picture.value = true
                            live.value = true
                        }
                    }
                },
                refused = { refused -> pipes.execute { if (decoder === refused) refuse() } },
                lost = { failed -> pipes.execute { if (decoder === failed) restart() } },
                detail = VideoDetail { redrawDetail?.invoke() },
                heat = { pipes.heat },
                pace = ::pace,
                textureBacked = textureBacked
            )
        }
        shows()
    }

    private fun pace(): Long = when {
        !pipes.paced -> 0L
        System.nanoTime() - inputAt < WORKING_NANOS -> WORKING_PACE_NANOS
        else -> WATCHING_PACE_NANOS
    }

    protected inner class RemotePointers<T>(initial: T) {
        val shown: StateFlow<T>
            field = MutableStateFlow(initial)

        @Volatile
        var latest = initial
            private set

        private var presented: TimeMark? = null
        private var pending: Job? = null

        fun move(value: T) {
            latest = value
            if (pipes.paced) {
                if (pending != null) return
                val wait = presented?.let { WORKING_PACE_NANOS.nanoseconds - it.elapsedNow() }
                if (wait != null && wait.isPositive()) {
                    pending = work.launch {
                        delay(wait)
                        pending = null
                        publish()
                    }
                    return
                }
            }
            publish()
        }

        fun replace(value: T) {
            pending?.cancel()
            pending = null
            presented = null
            latest = value
            shown.value = value
        }

        private fun publish() {
            if (pipes.paced) presented = TimeSource.Monotonic.markNow()
            shown.value = latest
        }
    }

    private fun refuse() {
        decoder?.close()
        decoder = null
        shows()
        live.value = false
        undecodable.value = true
    }

    protected fun stale(at: Long = System.nanoTime() / 1000) {
        staleAt = at
        live.value = false
    }

    protected fun presented(timestamp: Long) {
        val current = decoder ?: return
        current.presented(timestamp) { crop ->
            region.value = crop
            execute {
                if (decoder !== current) return@execute
                picture.value = true
                live.value = timestamp / 1000 > staleAt
            }
        }
    }

    internal fun shows(surface: Surface) = this.surface === surface && picture.value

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
        if (openPipe != null && !watching) {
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
        openPipe = null
        watching = false
        holding = false
        settling?.cancel()
        disconnected()
        resetDecoder()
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

    protected val liveOrUnstarted: Boolean get() = if (decoder != null) live.value else staleAt == Long.MIN_VALUE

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
                openPipe = link.pipe
                resetDecoder()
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

    internal fun detail(pipe: String, update: ByteArray) {
        val current = decoder ?: return
        if (openPipe == pipe) current.detail.receive(update)
    }

    internal fun frame(
        pipe: String,
        stream: VideoStream,
        key: Boolean,
        shows: FrameRegion?,
        bytes: ByteBuffer
    ): Boolean {
        val decoder = decoder ?: return true
        if (openPipe != pipe) return true
        val took = decoder.frame(bytes, key, stream, shows)
        execute {
            if (openPipe != pipe || this.decoder !== decoder) return@execute
            pipes.wake(this)
            if (took && (!textureBacked || !decoder.showed)) live.value = decoder.showed
        }
        return took
    }

    internal fun message(pipe: String, json: ByteArray) {
        val message = runCatching { RuntimeJson.parseToJsonElement(json.decodeToString()) as? JsonObject }.getOrNull()
            ?: return
        execute {
            if (openPipe != pipe) return@execute
            if (part != WINDOW_PIPE) message.string("copied")?.let(copies::tryEmit)
            take(message)
        }
    }

    internal fun stale(pipe: String, stale: Boolean) {
        val at = System.nanoTime() / 1000
        execute {
            if (openPipe != pipe) return@execute
            if (stale) {
                stale(at)
            } else {
                staleAt = Long.MIN_VALUE
                if (decoder?.showed == true && picture.value) live.value = true
                if (pipes.paced) decoder?.newest()
            }
        }
    }

    protected fun restart() {
        if (decoder != null) link.pipe?.let(pipes::restart)
    }

    protected fun post(value: JsonObject, motion: Boolean = false) {
        if (active) link.send(byteArrayOf(0) + value.toString().encodeToByteArray(), motion)
    }

    override fun close() = pipes.execute {
        closed = true
        active = false
        disconnect()
        pipes.unfollow(this)
        joining?.cancel()
        link.close()
        surface = null
    }

    private fun shows() = pipes.shows(this, active && decoder != null)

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
