package com.kodosi.mobile.runtime

import android.content.Context
import androidx.compose.ui.unit.IntSize
import com.kodosi.mobile.BuildConfig.KODOSI_FFI_OK
import com.kodosi.mobile.BuildConfig.KODOSI_FFI_RUNTIME_STOPPED
import com.kodosi.mobile.BuildConfig.KODOSI_FFI_SESSION_NOT_FOUND
import com.kodosi.mobile.BuildConfig.KODOSI_FFI_STALE_SUBSCRIPTION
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

interface TerminalLink {
    val subscriptionId: String
    val generation: Long

    fun onData(sequence: Long, bytes: ByteBuffer)

    fun onControl(json: ByteArray)

    fun onCheckpoint(nextSequence: Long, rows: Int, cols: Int, console: Boolean, snapshot: ByteBuffer): Int

    fun onConnectResult(result: Int)

    companion object {
        private val generations = AtomicLong()

        fun nextGeneration(): Long = generations.incrementAndGet()
    }
}

interface TerminalRuntime {
    fun connect(sessionId: String, link: TerminalLink): Int

    fun disconnect(sessionId: String, link: TerminalLink)

    fun input(sessionId: String, incarnationId: String, link: TerminalLink, bytes: ByteArray): Int
}

/**
 * The bridge calls the functions that start with `on` by their name, on threads of the runtime. Only
 * [onVideoFrame] may block, and a buffer is valid only during the call.
 */
class RuntimeHandle(private val video: VideoPipes) : TerminalRuntime {
    sealed interface Start {
        data object Started : Start

        data object Incompatible : Start

        data class Failed(val message: String?) : Start
    }

    val events = RuntimeEventInbox()

    @Volatile
    private var handle = 0L

    @Volatile
    internal var talkSpeaker: TalkPlayback? = null
    private val links = ConcurrentHashMap<String, TerminalLink>()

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
        events.close()
    }

    fun send(json: ByteArray): Int? = handle.takeIf { it != 0L }?.let { NativeRuntime.sendCommand(it, json) }

    override fun connect(sessionId: String, link: TerminalLink): Int {
        links[sessionId] = link
        val current = handle.takeIf { it != 0L } ?: return KODOSI_FFI_RUNTIME_STOPPED
        return NativeRuntime.terminalConnect(current, sessionId, link.subscriptionId, link.generation)
    }

    override fun disconnect(sessionId: String, link: TerminalLink) {
        links.remove(sessionId, link)
        val current = handle.takeIf { it != 0L } ?: return
        NativeRuntime.terminalDisconnect(current, sessionId, link.subscriptionId, link.generation)
    }

    override fun input(sessionId: String, incarnationId: String, link: TerminalLink, bytes: ByteArray): Int {
        val current = handle.takeIf { it != 0L } ?: return KODOSI_FFI_RUNTIME_STOPPED
        return NativeRuntime.terminalInput(
            current,
            sessionId,
            incarnationId,
            link.subscriptionId,
            link.generation,
            bytes
        )
    }

    fun watchVideo(pipe: String) = video(pipe, "watch", NativeRuntime::videoWatch)

    fun restartVideo(pipe: String) = video(pipe, "restart", NativeRuntime::videoRestart)

    fun unwatchVideo(pipe: String) = video(pipe, "unwatch", NativeRuntime::videoUnwatch)

    private fun video(pipe: String, act: String, call: (Long, String) -> Int) {
        val current = handle.takeIf { it != 0L } ?: return
        val result = call(current, pipe)
        if (result != KODOSI_FFI_OK && result != KODOSI_FFI_SESSION_NOT_FOUND) RuntimeEventFaults.video(act, result)
    }

    private fun link(sessionId: String, subscriptionId: String, generation: Long): TerminalLink? =
        links[sessionId]?.takeIf { it.subscriptionId == subscriptionId && it.generation == generation }

    fun onEvent(json: ByteArray) = events.push(json)

    fun onTerminalData(sessionId: String, subscriptionId: String, generation: Long, sequence: Long, bytes: ByteBuffer) {
        link(sessionId, subscriptionId, generation)?.onData(sequence, bytes)
    }

    fun onTerminalControl(sessionId: String, subscriptionId: String, generation: Long, json: ByteArray) {
        link(sessionId, subscriptionId, generation)?.onControl(json)
    }

    fun onTerminalConnectResult(sessionId: String, subscriptionId: String, generation: Long, result: Int) {
        link(sessionId, subscriptionId, generation)?.onConnectResult(result)
    }

    fun onTerminalCheckpoint(
        sessionId: String,
        subscriptionId: String,
        generation: Long,
        nextSequence: Long,
        rows: Int,
        cols: Int,
        console: Boolean,
        snapshot: ByteBuffer
    ): Int = link(sessionId, subscriptionId, generation)?.onCheckpoint(nextSequence, rows, cols, console, snapshot)
        ?: KODOSI_FFI_STALE_SUBSCRIPTION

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
