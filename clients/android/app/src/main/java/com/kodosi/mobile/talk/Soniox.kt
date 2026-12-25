package com.kodosi.mobile.talk

import android.annotation.SuppressLint
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.util.Base64
import com.kodosi.mobile.BuildConfig.KODOSI_MICROPHONE_RATE
import com.kodosi.mobile.BuildConfig.KODOSI_VOICE_RATE
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.string
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.log10
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

internal class SonioxHearing(
    private val speech: SpeechAccount,
    revision: Long,
    private val hears: SpeechHearing.Hears
) {
    private var recording: Job? = null
    private var stopped = false
    private val stream = speech.Stream(
        revision,
        frame = { frame ->
            if (!stopped) {
                val text = frame.string("text").orEmpty()
                if (frame.flag("settled")) hears.segment(text) else hears.partial(text)
            }
        },
        ended = { problem ->
            if (!stopped) {
                problem?.let(speech.report)
                hears.stopped(null)
            }
        }
    )

    fun start() {
        stream.open(fields("kind" to "dictation", "languages" to SpeechAccount.languages())) {
            if (!stopped) record()
        }
    }

    fun flush() {
        stream.send(fields("kind" to "flush"))
    }

    fun stop() {
        stopped = true
        recording?.cancel()
        stream.cancel()
    }

    private fun record() {
        recording = speech.scope.launch {
            try {
                microphone.withLock { capture() }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                if (!stopped) hears.stopped(TalkNote.FAILED)
            }
        }
    }

    @SuppressLint("MissingPermission")
    private suspend fun capture() = withContext(Dispatchers.IO) {
        val format = AudioFormat.Builder()
            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
            .setSampleRate(KODOSI_MICROPHONE_RATE)
            .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
            .build()
        val mic = AudioRecord.Builder()
            .setAudioSource(MediaRecorder.AudioSource.VOICE_RECOGNITION)
            .setAudioFormat(format)
            .setBufferSizeInBytes(
                maxOf(AudioRecord.getMinBufferSize(KODOSI_MICROPHONE_RATE, format.channelMask, format.encoding), 5120)
            )
            .build()
        try {
            mic.startRecording()
            check(mic.recordingState == AudioRecord.RECORDSTATE_RECORDING)
            withContext(Dispatchers.Main) { if (!stopped) hears.listening(true) }
            val data = ByteArray(640)
            val samples = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN).asShortBuffer()
            var frames = 0
            while (isActive) {
                val count = mic.read(data, 0, data.size, AudioRecord.READ_BLOCKING)
                check(count > 0)
                check(
                    stream.send(
                        fields(
                            "kind" to "audio",
                            "data" to Base64.encodeToString(data, 0, count, Base64.NO_WRAP)
                        )
                    )
                )
                if (++frames % 3 == 0) {
                    var power = 0.0
                    for (i in 0 until count / 2) {
                        val sample = samples[i] / 32768.0
                        power += sample * sample
                    }
                    val db = 10.0 * log10((power * 2 / count).coerceAtLeast(1e-9))
                    withContext(Dispatchers.Main) {
                        if (!stopped) hears.level(((db + 60) * 12 / 40 - 2).toFloat())
                    }
                }
            }
        } finally {
            try {
                if (mic.recordingState == AudioRecord.RECORDSTATE_RECORDING) mic.stop()
            } finally {
                mic.release()
            }
        }
    }

    private companion object {
        val microphone = Mutex()
    }
}

internal class SonioxReader(
    private val speech: SpeechAccount,
    revision: Long,
    private val manager: AudioManager,
    private val done: () -> Unit
) {
    private val buffers = Channel<ByteArray>(32)
    private var playback: Job? = null
    private val stream = speech.Stream(
        revision,
        frame = { frame ->
            val audio = try {
                frame.string("data")?.let { Base64.decode(it, Base64.NO_WRAP) }
            } catch (_: IllegalArgumentException) {
                null
            }
            if (audio == null || audio.isEmpty() || audio.size % 2 != 0 || buffers.trySend(audio).isFailure) done()
        },
        ended = { problem ->
            buffers.close()
            if (problem != null) {
                speech.report(problem)
                done()
            }
        }
    )

    fun read(text: String, language: String) {
        playback = speech.scope.launch {
            try {
                play()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                buffers.cancel()
            }
            done()
        }
        stream.open(fields("kind" to "read", "text" to text, "language" to language.ifBlank { "en" }))
    }

    fun stop() {
        stream.cancel()
        playback?.cancel()
        buffers.cancel()
    }

    private suspend fun play() = withContext(Dispatchers.IO) {
        val attributes = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
        val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
            .setAudioAttributes(attributes)
            .setWillPauseWhenDucked(true)
            .setOnAudioFocusChangeListener { change ->
                if (change < 0) speech.scope.launch { done() }
            }
            .build()
        val format = AudioFormat.Builder()
            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
            .setSampleRate(KODOSI_VOICE_RATE)
            .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
            .build()
        val track = AudioTrack.Builder()
            .setAudioAttributes(attributes)
            .setAudioFormat(format)
            .setBufferSizeInBytes(
                maxOf(AudioTrack.getMinBufferSize(KODOSI_VOICE_RATE, format.channelMask, format.encoding), 3840)
            )
            .setTransferMode(AudioTrack.MODE_STREAM)
            .build()
        var focused = false
        try {
            check(track.state == AudioTrack.STATE_INITIALIZED)
            track.startThresholdInFrames = 1
            focused = manager.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
            check(focused)
            var frames = 0L
            track.play()
            for (audio in buffers) {
                for (offset in audio.indices step SLICE_BYTES) {
                    // Each write waits for room, so a slice is as long as stopping can take.
                    ensureActive()
                    val count = minOf(SLICE_BYTES, audio.size - offset)
                    check(track.write(audio, offset, count, AudioTrack.WRITE_BLOCKING) == count)
                    frames += count / 2
                }
            }
            // What was written last still has to sound.
            delay((frames - track.playbackHeadPosition) * 1000 / KODOSI_VOICE_RATE)
            track.stop()
        } finally {
            try {
                if (track.playState == AudioTrack.PLAYSTATE_PLAYING) {
                    track.pause()
                    track.flush()
                }
            } finally {
                track.release()
                if (focused) manager.abandonAudioFocusRequest(focus)
            }
        }
    }

    private companion object {
        const val SLICE_BYTES = 2_400
    }
}
