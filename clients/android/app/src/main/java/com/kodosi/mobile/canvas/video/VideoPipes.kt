package com.kodosi.mobile.canvas.video

import android.content.Context
import android.net.wifi.WifiManager
import android.os.PowerManager
import android.util.Log
import androidx.compose.ui.unit.IntSize
import com.kodosi.mobile.canvas.browser.BrowserFeed
import com.kodosi.mobile.canvas.files.DocumentLink
import com.kodosi.mobile.canvas.screen.ScreenFeed
import com.kodosi.mobile.canvas.screen.hasDesktopRun
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeHandle
import com.kodosi.mobile.sessions.RuntimeSession
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeMark
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

internal const val WINDOW_PIPE = "desktop-window"

class VideoPipes(
    private val commands: CommandSink,
    thread: Executor = Executors.newSingleThreadExecutor { Thread(it, "Kodosi video") },
    private val wifi: StreamingWifi? = null,
    power: PowerManager? = null
) : Executor by thread {
    val dispatcher: CoroutineDispatcher = thread.asCoroutineDispatcher()

    @Volatile
    var runtime: RuntimeHandle? = null

    @Volatile
    var paced = false

    private val work = CoroutineScope(SupervisorJob() + dispatcher)
    private val links = mutableListOf<DocumentLink>()
    private val feeds = mutableListOf<VideoFeed>()
    private val watched = ConcurrentHashMap<String, VideoFeed>()

    private val kept = mutableMapOf<Pair<String, String>, VideoFeed>()
    private val previews = linkedSetOf<VideoFeed>()
    private val showing = mutableSetOf<VideoFeed>()
    private val chosen = mutableMapOf<String, String>()
    private lateinit var lastWake: TimeMark
    private var awake: Job? = null
    private var hot = false

    @Volatile
    internal var heat = PowerManager.THERMAL_STATUS_NONE
        private set

    init {
        power?.addThermalStatusListener { status -> execute { heated(status) } }
    }

    fun frame(pipe: String, codec: Int, size: IntSize, key: Boolean, region: FloatArray?, bytes: ByteBuffer): Boolean {
        val feed = watched[pipe] ?: return true
        val stream = VideoStream(VideoCodec.of(codec) ?: return false, size)
        return feed.frame(pipe, stream, key, region?.let { FrameRegion(it[0], it[1], it[2], it[3]) }, bytes)
    }

    fun message(pipe: String, json: ByteArray) {
        watched[pipe]?.message(pipe, json)
    }

    internal fun detail(pipe: String, patch: VideoPatch) {
        watched[pipe]?.detail(pipe, patch)
    }

    fun sound(pipe: String, stream: Int, pcm: ShortArray) {
        (watched[pipe] as? BrowserFeed)?.sound?.value?.receive(stream, pcm)
    }

    fun stale(pipe: String, stale: Boolean) {
        watched[pipe]?.stale(pipe, stale)
    }

    internal fun shows(feed: VideoFeed, on: Boolean) {
        if (on) showing.add(feed) else showing.remove(feed)
        if (showing.isEmpty()) rest()
    }

    internal fun wake(feed: VideoFeed) {
        if (feed !in showing) return
        lastWake = TimeSource.Monotonic.markNow()
        if (awake != null) return
        wifi?.keep(true)
        awake = work.launch {
            while (lastWake.elapsedNow() < QUIET) delay(QUIET - lastWake.elapsedNow())
            awake = null
            wifi?.keep(false)
        }
    }

    private fun rest() {
        val check = awake ?: return
        check.cancel()
        awake = null
        wifi?.keep(false)
    }

    internal fun scale(density: Float) = if (hot) (density / 2).coerceAtLeast(1f) else density

    private fun heated(status: Int) {
        heat = status
        val hotNow = status >= PowerManager.THERMAL_STATUS_SEVERE ||
            (hot && status >= PowerManager.THERMAL_STATUS_MODERATE)
        if (hotNow == hot) return
        hot = hotNow
        feeds.forEach(VideoFeed::rescale)
    }

    internal fun link(feed: VideoFeed, key: String): DocumentLink {
        val link = DocumentLink(commands, work, feed.session, key, onClose = { links.remove(it) }) { pipe, open ->
            if (open) {
                watched[pipe] = feed
                runtime?.watchVideo(pipe)
            } else {
                watched.remove(pipe)
                runtime?.unwatchVideo(pipe)
            }
        }
        execute { links.add(link) }
        return link
    }

    internal fun restart(pipe: String) {
        runtime?.restartVideo(pipe)
    }

    fun receive(event: RuntimeEvent) {
        if (event.type !in LIFECYCLE) return
        execute { links.toList().forEach { it.receive(event) } }
    }

    fun renewPipes() = execute { links.toList().forEach(DocumentLink::renewAfterLoss) }

    fun choose(session: String, part: String) = execute {
        chosen[session] = part
        feeds.firstOrNull { it.session == session && it.part == part }?.chosen()
    }

    fun forget(session: String) = execute { chosen -= session }

    internal fun takeChoice(feed: VideoFeed) = chosen.remove(feed.session, feed.part)

    internal fun follow(feed: VideoFeed) {
        feeds += feed
    }

    internal fun unfollow(feed: VideoFeed) {
        feeds -= feed
    }

    fun screen(session: String): ScreenFeed =
        kept.getOrPut(session to SCREEN) { ScreenFeed(this, session, work, VideoCodec.decodable) } as ScreenFeed

    internal fun window(session: String, run: String): ScreenFeed {
        val key = session to WINDOW_PIPE
        val current = kept[key] as? ScreenFeed
        if (current != null && current.run == run) return current
        current?.let(::drop)
        return ScreenFeed(this, session, work, VideoCodec.decodable, run).also { kept[key] = it }
    }

    fun browser(session: String): BrowserFeed =
        kept.getOrPut(session to BROWSER) { BrowserFeed(this, session, work, VideoCodec.decodable) } as BrowserFeed

    fun keep(sessions: List<RuntimeSession>) {
        if (kept.isEmpty()) return
        val byId = sessions.associateBy { it.id }
        kept.entries.removeAll { (key, feed) ->
            val session = byId[key.first]
            val gone = when (key.second) {
                SCREEN -> session?.canvas?.screen == null
                WINDOW_PIPE -> session?.hasDesktopRun != true
                BROWSER -> session?.canvas?.browser == null
                else -> true
            }
            if (gone) drop(feed)
            gone
        }
    }

    // Keep the session's zoom and controls, but only the most recent offscreen pictures.
    internal fun takePreview(feed: VideoFeed) {
        previews.remove(feed)
    }

    internal fun keepPreview(feed: VideoFeed) {
        if (kept[feed.session to feed.part] !== feed) return
        previews.remove(feed)
        previews.add(feed)
        if (previews.size > MAX_PREVIEWS) {
            val oldest = previews.first()
            previews.remove(oldest)
            oldest.freeStill()
        }
    }

    fun trim() {
        previews.clear()
        kept.values.forEach(VideoFeed::freeStill)
    }

    private fun drop(feed: VideoFeed) {
        previews.remove(feed)
        feed.close()
        feed.freeStill()
    }

    fun reset() {
        kept.values.forEach(::drop)
        kept.clear()
        execute {
            links.toList().forEach(DocumentLink::close)
            chosen.clear()
        }
    }

    private companion object {
        const val MAX_PREVIEWS = 2
        val QUIET = 5.seconds
        const val SCREEN = "screen"
        const val BROWSER = "browser"
        val LIFECYCLE = setOf("document.opened", "document.lost", "document.closed")
    }
}

class StreamingWifi(context: Context) {
    private val lock = context.getSystemService(WifiManager::class.java)
        ?.createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "Kodosi video")
        ?.apply { setReferenceCounted(false) }

    fun keep(on: Boolean) {
        val wifi = lock ?: return
        if (wifi.isHeld == on) return
        try {
            if (on) wifi.acquire() else wifi.release()
        } catch (error: RuntimeException) {
            Log.w("Kodosi", "Could not change low latency Wi-Fi mode.", error)
        }
    }
}
