package com.kodosi.mobile.canvas.browser

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import com.kodosi.mobile.BuildConfig.KODOSI_VIDEO_SOUND_RATE
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** The sound of a page. It ends when something else needs the speaker or the headphones are gone. */
internal class BrowserSound(
    context: Context,
    val stream: Int,
    scope: CoroutineScope,
    private val interrupted: () -> Unit
) : AutoCloseable {
    private val context = context.applicationContext
    private val started = CompletableDeferred<Unit>()
    val waiting get() = !started.isCompleted

    suspend fun awaitSound() = started.await()

    private val packets = Channel<ShortArray>(capacity = 3, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    private val playback = scope.launch(Dispatchers.Default) {
        try {
            val unplugged = {
                cancel()
                interrupted()
            }
            Route(this@BrowserSound.context, unplugged).use {
                while (true) {
                    var packet: ShortArray? = packets.receive()
                    Speaker(this@BrowserSound.context, interrupted).use { speaker ->
                        while (packet != null) {
                            if (!speaker.play(packet)) return@launch interrupted()
                            packet = withTimeoutOrNull(500) { packets.receive() }
                        }
                    }
                }
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: RuntimeException) {
            interrupted()
        } finally {
            packets.cancel()
        }
    }

    fun receive(id: Int, pcm: ShortArray) {
        if (id == stream && pcm.size == SAMPLES && packets.trySend(pcm).isSuccess && waiting) started.complete(Unit)
    }

    override fun close() {
        packets.cancel()
        playback.cancel()
    }

    private companion object {
        const val RATE = KODOSI_VIDEO_SOUND_RATE
        const val PACKET_MS = 10
        const val FRAMES = RATE * PACKET_MS / 1000
        const val SAMPLES = FRAMES * 2
    }

    private class Route(private val context: Context, private val unplugged: () -> Unit) :
        BroadcastReceiver(),
        AutoCloseable {
        init {
            context.registerReceiver(
                this,
                IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY),
                Context.RECEIVER_NOT_EXPORTED
            )
        }

        override fun onReceive(context: Context, intent: Intent) {
            if (intent.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY) unplugged()
        }

        override fun close() = context.unregisterReceiver(this)
    }

    private class Speaker(context: Context, interrupted: () -> Unit) : AutoCloseable {
        private val audio = context.getSystemService(AudioManager::class.java)
        private val attributes = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
            .build()
        private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(attributes)
            .setOnAudioFocusChangeListener { change ->
                if (change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) {
                    interrupted()
                }
            }
            .build()
        private val track: AudioTrack
        private var focused = false

        init {
            val layout = AudioFormat.CHANNEL_OUT_STEREO
            val pcm = AudioFormat.ENCODING_PCM_16BIT
            val minimum = AudioTrack.getMinBufferSize(RATE, layout, pcm)
            check(minimum > 0)
            track = AudioTrack.Builder()
                .setAudioAttributes(attributes)
                .setAudioFormat(
                    AudioFormat.Builder().setSampleRate(RATE).setChannelMask(layout).setEncoding(pcm).build()
                )
                .setTransferMode(AudioTrack.MODE_STREAM)
                .setBufferSizeInBytes(maxOf(minimum, SAMPLES * 2 * 6))
                .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
                .build()
            try {
                check(track.state == AudioTrack.STATE_INITIALIZED)
                track.setBufferSizeInFrames(maxOf(FRAMES * 6, (minimum + 3) / 4))
                track.setStartThresholdInFrames(FRAMES * 2)
                check(audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED)
                focused = true
                track.play()
            } catch (error: RuntimeException) {
                close()
                throw error
            }
        }

        /** False when the track is lost. */
        suspend fun play(packet: ShortArray): Boolean {
            var offset = 0
            var remaining = PACKET_MS
            while (offset < packet.size) {
                currentCoroutineContext().ensureActive()
                val count = track.write(packet, offset, packet.size - offset, AudioTrack.WRITE_NON_BLOCKING)
                if (count < 0) return false
                if (count == 0) {
                    if (remaining <= 0) break
                    delay(2)
                    remaining -= 2
                }
                offset += count
            }
            return true
        }

        override fun close() {
            try {
                if (track.playState == AudioTrack.PLAYSTATE_PLAYING) {
                    track.pause()
                    track.flush()
                }
            } finally {
                track.release()
                if (focused) audio.abandonAudioFocusRequest(focus)
            }
        }
    }
}
