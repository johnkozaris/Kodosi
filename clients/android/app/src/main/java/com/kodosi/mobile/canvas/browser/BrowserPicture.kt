package com.kodosi.mobile.canvas.browser

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.BrowserTab
import com.kodosi.mobile.canvas.CanvasBrowser
import com.kodosi.mobile.canvas.screen.RESTING
import com.kodosi.mobile.canvas.video.VideoCover
import com.kodosi.mobile.canvas.video.VideoShows
import com.kodosi.mobile.canvas.video.VideoZoom
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.DarkColors
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.raised
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeoutOrNull

/** The page as the computer shows it, and over it what keeps it away: no connection, a browser that sleeps. */
@Composable
internal fun BrowserPicture(
    model: AppModel,
    session: RuntimeSession,
    feed: BrowserFeed,
    browser: CanvasBrowser,
    tab: BrowserTab?,
    offline: String?,
    awake: Boolean,
    connected: Boolean,
    pasteTooLarge: () -> Unit,
    modifier: Modifier,
    shown: (BrowserSurface) -> Unit
) {
    val window by feed.window.collectAsStateWithLifecycle()
    val picture by feed.picture.collectAsStateWithLifecycle()
    val live by feed.live.collectAsStateWithLifecycle()
    val still by feed.still.collectAsStateWithLifecycle()
    val pictureSize by feed.pictureSize.collectAsStateWithLifecycle()
    val failure by feed.failure.collectAsStateWithLifecycle()
    val undecodable by feed.undecodable.collectAsStateWithLifecycle()
    val zoom = remember(feed, tab?.id, tab?.url) { mutableStateOf(VideoZoom()) }
    val page = IntSize(window?.width ?: 0, window?.height ?: 0)
    val instead = when {
        offline != null -> VideoShows.Note(AppSymbol.OFFLINE, offline)

        failure != null || undecodable || browser.problem != null ->
            VideoShows.Note(AppSymbol.WARNING, stringResource(R.string.browser_cant_show), retries = true)

        else -> browser.getting?.let { VideoShows.Getting(it) }
    }
    val shows = VideoShows.of(instead, live = live && picture, kept = picture || still != null)
    val retry = {
        feed.retry()
        if (browser.state == CanvasBrowser.State.ASLEEP) model.act { model.canvas.wake(session.id) }
    }
    Box(modifier.fillMaxWidth().clipToBounds().background(DarkColors.terminal)) {
        key(feed) {
            AndroidView(
                factory = {
                    BrowserSurface(it, feed).also { created ->
                        created.pasteTooLarge = pasteTooLarge
                        shown(created)
                    }
                },
                update = {
                    it.interactive = shows == VideoShows.Live && awake
                    it.typing = connected
                    it.show(page, pictureSize, zoom)
                },
                modifier = Modifier.fillMaxSize()
            )
        }
        val lastPicture = still
        if (shows == VideoShows.Resting && !picture && lastPicture != null) LastPicture(lastPicture, page, zoom)
        BrowserPointers(page, browser, feed, session, zoom.value)
        KodosiTheme(dark = true) {
            if (shows == VideoShows.Resting && (picture || still == null)) {
                Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.5f)))
            }
            VideoCover(shows, retry)
        }
        SoundHint(feed, shows == VideoShows.Live, Modifier.align(Alignment.TopCenter))
    }
}

/** The page as it was when it went to sleep, at the same zoom. */
@Composable
private fun LastPicture(picture: Bitmap, page: IntSize, zoom: State<VideoZoom>) = Image(
    picture.asImageBitmap(),
    null,
    Modifier.fillMaxSize().graphicsLayer {
        val framing = zoom.value
        val placement = framing.placement(page.width.toFloat(), page.height.toFloat(), size.width, size.height)
        val offset = placement?.translation(size.width, size.height) ?: Offset.Zero
        scaleX = framing.scale
        scaleY = framing.scale
        translationX = offset.x
        translationY = offset.y
    },
    contentScale = ContentScale.Fit,
    colorFilter = remember { ColorFilter.colorMatrix(ColorMatrix(RESTING.array)) }
)

/** A person listens and nothing is heard yet: what helps, for a few seconds. */
@Composable
private fun SoundHint(feed: BrowserFeed, live: Boolean, modifier: Modifier) {
    val colors = KodosiTheme.colors
    val sound by feed.sound.collectAsStateWithLifecycle()
    var shown by remember(feed) { mutableStateOf(false) }
    LaunchedEffect(sound) {
        shown = false
        val listener = sound ?: return@LaunchedEffect
        delay(1000)
        if (listener.waiting) {
            shown = true
            withTimeoutOrNull(4000) { listener.awaitSound() }
            shown = false
        }
    }
    if (!shown || sound == null || !live) return
    Text(
        stringResource(R.string.browser_sound_hint),
        modifier = modifier.padding(12.dp)
            .raised(colors, RoundedCornerShape(16.dp), fill = colors.lifted)
            .padding(horizontal = 16.dp, vertical = 9.dp),
        style = KodosiType.footnote,
        color = colors.ink
    )
}
