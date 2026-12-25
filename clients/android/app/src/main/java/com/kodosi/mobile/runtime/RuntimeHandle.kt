package com.kodosi.mobile.runtime

import android.content.Context
import androidx.annotation.Keep
import androidx.compose.ui.unit.IntSize
import com.kodosi.mobile.BuildConfig.KODOSI_FFI_OK
import com.kodosi.mobile.BuildConfig.KODOSI_FFI_RUNTIME_STOPPED
import com.kodosi.mobile.BuildConfig.KODOSI_FFI_SESSION_NOT_FOUND
import com.kodosi.mobile.BuildConfig.KODOSI_FFI_STALE
import com.kodosi.mobile.BuildConfig.KODOSI_PIPE_NAME_BYTES
import com.kodosi.mobile.BuildConfig.KODOSI_TALK_HUSH
import com.kodosi.mobile.BuildConfig.KODOSI_TALK_SENTENCE_END
import com.kodosi.mobile.BuildConfig.KODOSI_TALK_SOUND
import com.kodosi.mobile.BuildConfig.KODOSI_VIDEO_FAILED
import com.kodosi.mobile.BuildConfig.KODOSI_VIDEO_KEY
import com.kodosi.mobile.BuildConfig.KODOSI_VIDEO_TAKEN
import com.kodosi.mobile.canvas.video.VideoPatch
import com.kodosi.mobile.canvas.video.VideoPipes
import com.kodosi.mobile.dosi.TalkPlayback
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow

/** What the runtime says to the app, in its order. */
sealed interface RuntimeNews {
    class Event(val event: RuntimeEvent) : RuntimeNews

    class Unreadable(val reason: String) : RuntimeNews

    /** A whole frame that came through a pipe. */
    class Frame(val pipe: String, val bytes: ByteArray) : RuntimeNews
}

/** A view of a terminal, as the runtime talks with it. */
abstract class TerminalLink {
    /** The number that the runtime knows it by. */
    val view: Long = views.incrementAndGet()

    abstract fun onData(bytes: ByteBuffer)

    abstract fun onControl(json: ByteArray)

    abstract fun onCheckpoint(rows: Int, cols: Int, console: Boolean, snapshot: ByteBuffer): Int

    abstract fun onConnectResult(result: Int)

    private companion object {
        val views = AtomicLong()
    }
}

interface TerminalRuntime {
    fun connect(sessionId: String, link: TerminalLink): Int

    fun disconnect(link: TerminalLink)

    fun input(link: TerminalLink, bytes: ByteArray): Int
}

/**
 * The bridge calls the functions that start with `on` by their name, on threads of the runtime. Only
 * [onVideoFrame] may block, and a buffer is valid only during the call.
 */
@Keep
class RuntimeHandle(private val video: VideoPipes) : TerminalRuntime {
    sealed interface Start {
        data object Started : Start

        data object Incompatible : Start

        data class Failed(val message: String?) : Start
    }

    private val newsWait = Channel<Unit>(Channel.CONFLATED)

    val news: Flow<RuntimeNews> = flow {
        val pipe = ByteArray(KODOSI_PIPE_NAME_BYTES - 1)
        for (some in newsWait) {
            while (true) {
                val bytes = NativeRuntime.nextNews(handle, pipe) ?: break
                emit(if (pipe[0] == 0.toByte()) event(bytes) else RuntimeNews.Frame(pipe.decodeToString(), bytes))
            }
        }
    }

    private fun event(json: ByteArray): RuntimeNews = try {
        RuntimeNews.Event(RuntimeEvent.parse(json))
    } catch (failure: IllegalArgumentException) {
        RuntimeNews.Unreadable(failure.message.orEmpty())
    }

    @Volatile
    private var handle = 0L

    @Volatile
    internal var talkSpeaker: TalkPlayback? = null
    private val links = ConcurrentHashMap<Long, TerminalLink>()

    fun start(context: Context, language: String): Start {
        if (!NativeRuntime.matches()) return Start.Incompatible
        KeystoreSecrets.initialize(context)
        if (NativeRuntime.prepare(context.applicationContext) != KODOSI_FFI_OK) return Start.Failed(null)
        NativeRuntime.setLanguage(language)
        val started = NativeRuntime.start(this)
        if (started == 0L) return Start.Failed(NativeRuntime.lastStartFailure())
        handle = started
        return Start.Started
    }

    fun stop() {
        val current = handle
        handle = 0
        talkSpeaker = null
        links.clear()
        if (current != 0L) NativeRuntime.stop(current)
    }

    fun send(json: ByteArray): Int? = handle.takeIf { it != 0L }?.let { NativeRuntime.sendCommand(it, json) }

    fun sendFrame(pipe: String, frame: ByteArray): Int? =
        handle.takeIf { it != 0L }?.let { NativeRuntime.pipeSend(it, pipe, frame) }

    override fun connect(sessionId: String, link: TerminalLink): Int {
        links[link.view] = link
        val current = handle.takeIf { it != 0L } ?: return KODOSI_FFI_RUNTIME_STOPPED
        return NativeRuntime.terminalConnect(current, sessionId, link.view)
    }

    override fun disconnect(link: TerminalLink) {
        links.remove(link.view)
        val current = handle.takeIf { it != 0L } ?: return
        NativeRuntime.terminalDisconnect(current, link.view)
    }

    override fun input(link: TerminalLink, bytes: ByteArray): Int {
        val current = handle.takeIf { it != 0L } ?: return KODOSI_FFI_RUNTIME_STOPPED
        return NativeRuntime.terminalInput(current, link.view, bytes)
    }

    fun watchVideo(pipe: String) = video(pipe, "watch", NativeRuntime::videoWatch)

    fun restartVideo(pipe: String) = video(pipe, "restart", NativeRuntime::videoRestart)

    fun unwatchVideo(pipe: String) = video(pipe, "unwatch", NativeRuntime::videoUnwatch)

    private fun video(pipe: String, act: String, call: (Long, String) -> Int) {
        val current = handle.takeIf { it != 0L } ?: return
        val result = call(current, pipe)
        if (result != KODOSI_FFI_OK && result != KODOSI_FFI_SESSION_NOT_FOUND) RuntimeEventFaults.video(act, result)
    }

    fun onEvents() {
        newsWait.trySend(Unit)
    }

    fun onTerminalData(view: Long, bytes: ByteBuffer) {
        links[view]?.onData(bytes)
    }

    fun onTerminalControl(view: Long, json: ByteArray) {
        links[view]?.onControl(json)
    }

    fun onTerminalConnectResult(view: Long, result: Int) {
        links[view]?.onConnectResult(result)
    }

    fun onTerminalCheckpoint(view: Long, rows: Int, cols: Int, console: Boolean, snapshot: ByteBuffer): Int =
        links[view]?.onCheckpoint(rows, cols, console, snapshot) ?: KODOSI_FFI_STALE

    fun onVideoFrame(
        pipe: String,
        codec: Int,
        kind: Int,
        width: Int,
        height: Int,
        region: FloatArray?,
        bytes: ByteBuffer
    ): Int {
        val took = video.frame(pipe, codec, IntSize(width, height), kind == KODOSI_VIDEO_KEY, region, bytes)
        return if (took) KODOSI_VIDEO_TAKEN else KODOSI_VIDEO_FAILED
    }

    fun onVideoMessage(pipe: String, json: ByteArray) = video.message(pipe, json)

    fun onVideoDetail(
        pipe: String,
        kind: Int,
        width: Int,
        height: Int,
        area: ShortArray,
        places: ShortArray,
        png: ByteArray
    ) = video.detail(pipe, VideoPatch.of(kind, IntSize(width, height), area, places, png))

    fun onVideoSound(pipe: String, stream: Int, pcm: ShortArray) = video.sound(pipe, stream, pcm)

    fun onVideoStale(pipe: String, stale: Boolean) = video.stale(pipe, stale)

    fun talkHear(samples: FloatArray, count: Int) {
        handle.takeIf { it != 0L }?.let { NativeRuntime.talkHear(it, samples, count) }
    }

    fun talkWords(done: String, pending: String, from: Double, to: Double, settled: Boolean) {
        handle.takeIf { it != 0L }?.let {
            NativeRuntime.talkWords(it, done.encodeToByteArray(), pending.encodeToByteArray(), from, to, settled)
        }
    }

    fun talkSounded(sentence: Long, ended: Boolean) {
        handle.takeIf { it != 0L }?.let { NativeRuntime.talkSounded(it, sentence, ended) }
    }

    fun onTalkSound(wave: Long, kind: Int, sentence: Long, samples: FloatArray) {
        val speaker = talkSpeaker ?: return
        when (kind) {
            KODOSI_TALK_SOUND -> speaker.sound(wave, sentence, samples)
            KODOSI_TALK_SENTENCE_END -> speaker.ended(wave, sentence)
            KODOSI_TALK_HUSH -> speaker.hush(wave)
        }
    }
}
