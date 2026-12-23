package com.kodosi.mobile.chat

import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.util.Base64
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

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
            .setSampleRate(RATE)
            .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
            .build()
        val track = AudioTrack.Builder()
            .setAudioAttributes(attributes)
            .setAudioFormat(format)
            .setBufferSizeInBytes(maxOf(AudioTrack.getMinBufferSize(RATE, format.channelMask, format.encoding), 3840))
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
            delay((frames - track.playbackHeadPosition) * 1000 / RATE)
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
        const val RATE = 24_000
        const val SLICE_BYTES = 2_400
    }
}
