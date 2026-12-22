package com.kodosi.mobile.canvas

import android.media.MediaCodec
import android.media.MediaFormat
import android.os.Handler
import android.os.HandlerThread
import android.os.PowerManager
import android.util.Log
import android.view.Surface
import androidx.compose.ui.unit.IntSize
import java.nio.ByteBuffer
import java.util.TreeMap
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay

// A slow display needs only the newest decoded picture. Its deadline is relative to
// the last presentation, so replacing it cannot postpone a refresh indefinitely.
internal class VideoPacer {
    private var pending: Int? = null
    private var shownAt = Long.MIN_VALUE

    fun take(): Int? = pending.also { pending = null }

    inline fun offer(index: Int, now: Long, gap: Long, discard: (Int) -> Unit): Long {
        take()?.let(discard)
        if (shownAt == Long.MIN_VALUE || gap == 0L) return 0
        val remaining = gap - (now - shownAt)
        if (remaining <= 0L) return 0
        pending = index
        return (remaining + 999_999) / 1_000_000
    }

    fun shown(now: Long) {
        shownAt = now
    }

    fun reset() {
        pending = null
        shownAt = Long.MIN_VALUE
    }
}

internal class VideoDecoder(
    private val surface: Surface,
    private val sized: (IntSize) -> Unit,
    private val rendered: (VideoDecoder) -> Unit,
    private val refused: (VideoDecoder) -> Unit,
    private val lost: (VideoDecoder) -> Unit,
    val detail: VideoDetail = VideoDetail {},
    private val heat: () -> Int = { PowerManager.THERMAL_STATUS_NONE },
    private val pace: () -> Long = { 0L },
    private val textureBacked: Boolean = false,
    private val decoders: (VideoCodec, IntSize) -> List<String> = ::deviceDecoders,
    private val fullSpeed: (String) -> Map<String, Int> = { fullSpeedRequest(it) }
) : AutoCloseable {
    private val thread = HandlerThread("Kodosi video decoder").apply { start() }
    private val handler = Handler(thread.looper)
    private val lock = ReentrantLock()

    private val changed = lock.newCondition()
    private var codec: MediaCodec? = null
    private var name: String? = null
    private var configured: Stream? = null
    private var closed = false
    private var waiting = true

    @Volatile
    var showed = false
        private set

    private var askedFullSpeed = false

    private var calling = false

    private var start: Keyframe? = null

    private var again: Keyframe? = null
    private val failures = mutableMapOf<String, Int>()
    private val buffers = ArrayDeque<Int>()
    private val crops = TreeMap<Long, FrameRegion?>()
    private var lastStamp = Long.MIN_VALUE

    private val pacer = VideoPacer()
    private var outputTime = 0L
    private val showHeld = Runnable { lock.withLock { if (!closed) showHeld() } }

    fun frame(bytes: ByteBuffer, key: Boolean, type: VideoCodec, crop: FrameRegion? = null): Boolean = lock.withLock {
        val damage = detail.takeDamage()
        if (closed) return true
        if (bytes.remaining() > MAX_FRAME) return false
        calling = true
        try {
            if (key) {
                again = null
                val size = type.pictureSize(bytes) ?: return false
                val stream = Stream(type, size)
                if (stream != configured) {
                    reset()
                    start = Keyframe(bytes.copied(), stream, crop, damage)
                    create(stream)
                }
            } else if (waiting || configured?.codec != type) {
                return false
            }
            val current = checkNotNull(codec)
            waiting = false
            var left = WAIT.inWholeNanoseconds
            while (buffers.isEmpty()) {
                if (left <= 0) {
                    // A failed Qualcomm decoder reports no error and keeps the frames queued to it.
                    if (!showed) fail()
                    return false
                }
                left = changed.awaitNanos(left)
                if (closed) return true
                if (codec !== current) return false
            }
            queue(current, bytes, crop, damage)
            true
        } catch (_: NoDecoder) {
            refused(this)
            true
        } catch (_: Exception) {
            fail()
            false
        } finally {
            calling = false
        }
    }

    private fun create(stream: Stream) {
        val (type, size) = stream
        val chosen = decoders(type, size).firstOrNull { failures.getOrDefault(it, 0) < TRIES } ?: throw NoDecoder()
        val request = if (chosen in refusingFullSpeed || heat() >= PowerManager.THERMAL_STATUS_MODERATE) {
            emptyMap()
        } else {
            fullSpeed(chosen)
        }
        name = chosen
        configured = stream
        val next = MediaCodec.createByCodecName(chosen)
        codec = next
        next.setCallback(
            object : MediaCodec.Callback() {
                override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {
                    lock.withLock {
                        if (closed || this@VideoDecoder.codec !== codec) return
                        buffers.addLast(index)
                        val keyframe = again
                        if (keyframe != null) {
                            again = null
                            try {
                                queue(codec, ByteBuffer.wrap(keyframe.bytes), keyframe.crop, keyframe.damage)
                                waiting = false
                            } catch (_: Exception) {
                                failed()
                                return
                            }
                        }
                        changed.signalAll()
                    }
                }

                override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
                    lock.withLock {
                        if (closed || this@VideoDecoder.codec !== codec) return
                        if (info.size <= 0) {
                            discard(codec, index)
                            return
                        }
                        val delay = pacer.offer(index, System.nanoTime(), pace()) {
                            handler.removeCallbacks(showHeld)
                            if (!discard(codec, it)) return
                        }
                        outputTime = info.presentationTimeUs
                        if (delay > 0) handler.postDelayed(showHeld, delay) else show(codec, index)
                    }
                }

                override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {
                    lock.withLock {
                        if (closed || this@VideoDecoder.codec !== codec) return
                        format.shownSize()?.let(sized)
                    }
                }

                override fun onError(codec: MediaCodec, error: MediaCodec.CodecException) {
                    lock.withLock {
                        if (closed || this@VideoDecoder.codec !== codec) return
                        failed()
                    }
                }
            },
            handler
        )
        val video = requireNotNull(next.codecInfo.getCapabilitiesForType(type.mime).videoCapabilities)
        val width = (size.width + video.widthAlignment - 1) / video.widthAlignment * video.widthAlignment
        val height = (size.height + video.heightAlignment - 1) / video.heightAlignment * video.heightAlignment
        askedFullSpeed = request.isNotEmpty()
        next.configure(
            MediaFormat.createVideoFormat(type.mime, width, height).apply {
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, MAX_FRAME)
                setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                // Qualcomm's driver rejects a large stream that requests both realtime priority and full speed.
                if (request.isEmpty()) setInteger(MediaFormat.KEY_PRIORITY, REALTIME)
                request.forEach { (key, value) -> setInteger(key, value) }
                val supported = next.supportedVendorParameters.toSet()
                VENDOR_LOW_LATENCY.filterKeys { it in supported }.forEach { (key, value) -> setInteger(key, value) }
            },
            surface,
            null,
            0
        )
        next.start()
    }

    private fun discard(codec: MediaCodec, index: Int): Boolean = try {
        codec.releaseOutputBuffer(index, false)
        true
    } catch (_: IllegalStateException) {
        failed()
        false
    }

    private fun show(codec: MediaCodec, index: Int) {
        try {
            // The boolean overload carries the input presentation time through to SurfaceTexture.
            if (textureBacked) {
                codec.releaseOutputBuffer(index, true)
            } else {
                codec.releaseOutputBuffer(index, System.nanoTime())
                detail.presented(outputTime)
            }
        } catch (_: IllegalStateException) {
            failed()
            return
        }
        pacer.shown(System.nanoTime())
        if (!showed) {
            showed = true
            start = null
            name?.let(failures::remove)
            if (!textureBacked) rendered(this)
        }
    }

    fun presented(timestamp: Long, publish: (FrameRegion?) -> Unit) {
        val crop = synchronized(crops) {
            if (!crops.containsKey(timestamp)) return
            crops[timestamp].also { crops.headMap(timestamp, true).clear() }
        }
        detail.presented(timestamp / 1000)
        publish(crop)
    }

    private fun showHeld() {
        handler.removeCallbacks(showHeld)
        val index = pacer.take() ?: return
        codec?.let { show(it, index) }
    }

    fun newest() {
        handler.post(showHeld)
    }

    private fun queue(codec: MediaCodec, bytes: ByteBuffer, crop: FrameRegion?, damage: ByteArray?) {
        val index = buffers.removeFirst()
        val input = codec.getInputBuffer(index) ?: throw IllegalStateException()
        val size = bytes.remaining()
        if (size > input.capacity()) throw IllegalStateException()
        input.clear()
        input.put(bytes.duplicate())
        val stamp = maxOf(System.nanoTime() / 1000, lastStamp + 1)
        lastStamp = stamp
        if (textureBacked) {
            synchronized(crops) {
                if (crops.size >= MAX_CROPS) crops.pollFirstEntry()
                crops[stamp * 1000] = crop
            }
        }
        codec.queueInputBuffer(index, 0, size, stamp, 0)
        detail.submitted(stamp, checkNotNull(configured).size, damage, crop)
    }

    private fun failed() {
        val heard = calling
        fail()
        if (!heard) lost(this)
    }

    private fun fail() {
        val failed = name.takeUnless { showed }
        val withRequest = askedFullSpeed
        reset()
        if (failed == null) return
        if (withRequest) {
            refusingFullSpeed += failed
        } else {
            failures[failed] = failures.getOrDefault(failed, 0) + 1
        }
        val keyframe = start ?: return
        try {
            create(keyframe.stream)
            again = keyframe
        } catch (_: NoDecoder) {
            refused(this)
        } catch (_: Exception) {
            fail()
        }
    }

    private fun reset() {
        val current = codec
        codec = null
        name = null
        askedFullSpeed = false
        configured = null
        showed = false
        again = null
        pacer.reset()
        detail.reset()
        handler.removeCallbacks(showHeld)
        try {
            current?.release()
        } catch (error: IllegalStateException) {
            Log.w("Kodosi", "Could not release the video decoder.", error)
        }
        buffers.clear()
        synchronized(crops) { crops.clear() }
        waiting = true
        changed.signalAll()
    }

    override fun close() {
        val released = CountDownLatch(1)
        val posted = handler.post {
            try {
                lock.withLock {
                    closed = true
                    reset()
                }
            } finally {
                thread.quitSafely()
                released.countDown()
            }
        }
        if (posted) released.await(CLOSE_MS, TimeUnit.MILLISECONDS)
    }

    // MediaFormat crop bounds are inclusive.
    private fun MediaFormat.shownSize(): IntSize? {
        fun side(whole: String, start: String, end: String) = if (containsKey(start) && containsKey(end)) {
            getInteger(end) - getInteger(start) + 1
        } else {
            getInteger(whole, 0)
        }
        val width = side(MediaFormat.KEY_WIDTH, MediaFormat.KEY_CROP_LEFT, MediaFormat.KEY_CROP_RIGHT)
        val height = side(MediaFormat.KEY_HEIGHT, MediaFormat.KEY_CROP_TOP, MediaFormat.KEY_CROP_BOTTOM)
        return IntSize(width, height).takeIf { width > 0 && height > 0 }
    }

    private fun ByteBuffer.copied() = ByteArray(remaining()).also { duplicate().get(it) }

    private class NoDecoder : Exception()

    private data class Stream(val codec: VideoCodec, val size: IntSize)

    private class Keyframe(val bytes: ByteArray, val stream: Stream, val crop: FrameRegion?, val damage: ByteArray?)

    private companion object {
        const val TRIES = 3
        const val MAX_FRAME = 16 * 1024 * 1024
        const val MAX_CROPS = 128
        const val REALTIME = 0
        val QUALCOMM = listOf("c2.qti.", "OMX.qcom.")
        const val CLOSE_MS = 500L

        val refusingFullSpeed: MutableSet<String> = ConcurrentHashMap.newKeySet()

        fun fullSpeedRequest(decoder: String): Map<String, Int> = if (QUALCOMM.any(decoder::startsWith)) {
            mapOf(MediaFormat.KEY_OPERATING_RATE to Short.MAX_VALUE.toInt())
        } else {
            emptyMap()
        }

        val WAIT = 1.seconds

        val VENDOR_LOW_LATENCY = mapOf(
            "vendor.qti-ext-dec-picture-order.enable" to 1,
            "vendor.qti-ext-dec-low-latency.enable" to 1,
            "vendor.rtc-ext-dec-low-latency.enable" to 1,
            "vendor.low-latency.enable" to 1,
            "vendor.hisi-ext-low-latency-video-dec.video-scene-for-low-latency-req" to 1,
            "vendor.hisi-ext-low-latency-video-dec.video-scene-for-low-latency-rdy" to -1
        )
    }
}
