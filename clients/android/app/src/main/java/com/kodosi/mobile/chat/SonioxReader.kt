package com.kodosi.mobile.chat

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.util.Base64
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

internal class SonioxReader(private val speech: SpeechAccount, revision: Long, private val done: () -> Unit) {
    private val buffers = Channel<ByteArray>(32)
    private var playback: Job? = null
    private val stream = speech.Stream(
        revision,
        frame = { frame ->
            val data = frame.string("data")
            if (data == null || buffers.trySend(Base64.decode(data, Base64.NO_WRAP)).isFailure) done()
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
        val format = AudioFormat.Builder()
            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
            .setSampleRate(24000)
            .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
            .build()
        val track = AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
            )
            .setAudioFormat(format)
            .setBufferSizeInBytes(maxOf(AudioTrack.getMinBufferSize(24000, format.channelMask, format.encoding), 3840))
            .setTransferMode(AudioTrack.MODE_STREAM)
            .build()
        try {
            var frames = 0L
            track.play()
            for (audio in buffers) {
                var offset = 0
                while (isActive && offset < audio.size) {
                    val count = track.write(audio, offset, minOf(960, audio.size - offset), AudioTrack.WRITE_BLOCKING)
                    check(count > 0)
                    offset += count
                    frames += count / 2
                }
            }
            withTimeoutOrNull(2000L) {
                while (track.playbackHeadPosition.toLong() < frames) delay(10)
            }
        } finally {
            track.pause()
            track.flush()
            track.release()
        }
    }
}
