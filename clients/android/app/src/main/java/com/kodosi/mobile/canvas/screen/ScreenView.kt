package com.kodosi.mobile.canvas.screen

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.video.CopiesToClipboard
import com.kodosi.mobile.canvas.video.FrameRegion
import com.kodosi.mobile.canvas.video.KeyboardButton
import com.kodosi.mobile.canvas.video.Placement
import com.kodosi.mobile.canvas.video.VideoCover
import com.kodosi.mobile.canvas.video.VideoShows
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.DarkColors
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.well
import kotlin.math.roundToInt

@Composable
fun ScreenView(
    model: AppModel,
    session: String,
    computer: String,
    shared: Boolean,
    offline: Boolean,
    desktop: DesktopState? = null
) {
    val run = desktop?.run
    val feed = remember(session, run) {
        if (run == null) model.video.screen(session) else model.video.window(session, run)
    }
    val access by feed.access.collectAsStateWithLifecycle()
    val generation by feed.generation.collectAsStateWithLifecycle()
    var view by remember(feed) { mutableStateOf<ScreenSurface?>(null) }
    var trackpad by remember(feed) { mutableStateOf(false) }
    var area by remember { mutableStateOf(IntSize.Zero) }
    DisposableEffect(feed, shared) {
        feed.share(shared)
        onDispose {}
    }
    LifecycleResumeEffect(feed) {
        feed.show(true)
        onPauseOrDispose { feed.show(false) }
    }
    if (desktop == null) CopiesToClipboard(feed) else FollowsWindow(feed, desktop, area)
    val writer = desktop?.inputGeneration
    val shows = screenShows(feed, computer, shared, offline)
    val controls =
        access?.input != false && (desktop == null || (writer != null && (generation == null || writer == generation)))
    val placement = rememberPlacement(feed, area)
    Column(Modifier.fillMaxSize()) {
        ScreenBar(feed, desktop, controls, trackpad, { trackpad = it }) {
            KeyboardButton(view, enabled = shows == VideoShows.Live && controls)
        }
        if (desktop == null && !controls && shows.pictured) {
            Text(
                stringResource(R.string.screen_uncontrolled, computer),
                Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, bottom = 6.dp),
                style = KodosiType.footnote,
                fontWeight = FontWeight.Medium,
                color = KodosiTheme.colors.caution
            )
        }
        Box(Modifier.weight(1f).fillMaxWidth().background(DarkColors.terminal).onSizeChanged { area = it }) {
            ScreenPicture(feed, placement, resting = shows == VideoShows.Resting, {
                it.pasteTooLarge = { model.notify(model.words.inputTooLarge) }
                view = it
            }) {
                it.interactive = shows == VideoShows.Live && (desktop == null || controls)
                it.typing = it.interactive
                it.trackpad = trackpad && controls
            }
            if (desktop != null && !controls) LooksOnly(feed)
            if (placement != null) {
                ScreenPointers(model, session, feed, desktop, controls, controls && trackpad, placement, area, shows)
            }
            KodosiTheme(dark = true) {
                VideoCover(shows, feed::retry)
            }
        }
    }
}

/** Keeps the window of an agent in view while the person follows it, and says who may write to it. */
@Composable
private fun FollowsWindow(feed: ScreenFeed, desktop: DesktopState, area: IntSize) {
    val marker by feed.windowMark.collectAsStateWithLifecycle()
    val following by feed.followsAgent.collectAsStateWithLifecycle()
    val placing by feed.placing.collectAsStateWithLifecycle()
    val density = LocalDensity.current.density
    LaunchedEffect(feed, marker, following, placing, area, density) {
        val mark = marker ?: return@LaunchedEffect
        feed.followMark(mark, area.width.toFloat(), area.height.toFloat(), density)
    }
    val writer = desktop.inputGeneration
    DisposableEffect(feed, writer) {
        feed.authorization = writer
        onDispose { feed.authorization = null }
    }
}

/** The live picture, an older one, or what stands in its place. */
@Composable
private fun screenShows(feed: ScreenFeed, computer: String, shared: Boolean, offline: Boolean): VideoShows {
    val picture by feed.picture.collectAsStateWithLifecycle()
    val live by feed.live.collectAsStateWithLifecycle()
    val failure by feed.failure.collectAsStateWithLifecycle()
    val undecodable by feed.undecodable.collectAsStateWithLifecycle()
    val access by feed.access.collectAsStateWithLifecycle()
    val away by feed.away.collectAsStateWithLifecycle()
    val instead = when {
        offline -> VideoShows.Note(AppSymbol.OFFLINE, stringResource(R.string.computer_offline, computer))

        !shared -> VideoShows.Note(AppSymbol.EYE_OFF, stringResource(R.string.screen_sharing_off, computer))

        away == ScreenFeed.Away.LOCKED ->
            VideoShows.Note(AppSymbol.LOCK, stringResource(R.string.screen_locked, computer))

        away == ScreenFeed.Away.ANOTHER_ACCOUNT ->
            VideoShows.Note(AppSymbol.PERSON, stringResource(R.string.screen_another_account, computer))

        away == ScreenFeed.Away.ASLEEP ->
            VideoShows.Note(AppSymbol.ASLEEP, stringResource(R.string.screen_asleep, computer))

        access?.screen == false ->
            VideoShows.Note(AppSymbol.RECORDING, stringResource(R.string.screen_allow_recording, computer))

        failure != null || undecodable ->
            VideoShows.Note(AppSymbol.WARNING, stringResource(R.string.screen_cant_show), retries = true)

        else -> null
    }
    return VideoShows.of(instead, live = live && picture, kept = picture)
}

@Composable
private fun rememberPlacement(feed: ScreenFeed, area: IntSize): Placement? {
    val zoom by feed.zoom.collectAsStateWithLifecycle()
    val placing by feed.placing.collectAsStateWithLifecycle()
    val region by feed.region.collectAsStateWithLifecycle()
    val control by feed.control.collectAsStateWithLifecycle()
    return remember(feed, zoom, placing, area, region, control) {
        feed.placement(area.width.toFloat(), area.height.toFloat())
    }
}

/** Which screen shows, and how the person moves in it. */
@Composable
private fun ScreenBar(
    feed: ScreenFeed,
    desktop: DesktopState?,
    controls: Boolean,
    trackpad: Boolean,
    useTrackpad: (Boolean) -> Unit,
    keyboard: @Composable () -> Unit
) {
    val live by feed.live.collectAsStateWithLifecycle()
    val zoom by feed.zoom.collectAsStateWithLifecycle()
    val following by feed.followsAgent.collectAsStateWithLifecycle()
    SpacedRow(4.dp, Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp)) {
        if (desktop == null) ScreenSources(feed, Modifier.weight(1f, fill = false))
        if (desktop?.phase == DesktopState.Phase.AGENT) {
            ScreenSwitch(stringResource(R.string.control_follow), following, enabled = live) {
                if (it) feed.followsAgent.value = true else feed.showWhole()
            }
        }
        if (zoom.scale > 1f) ActionIcon(AppSymbol.SHRINK, R.string.screen_whole, feed::showWhole)
        Box(Modifier.weight(1f))
        if (controls) {
            val hint = stringResource(R.string.screen_trackpad_hint)
            ScreenSwitch(stringResource(R.string.screen_trackpad), trackpad, hint = hint, toggle = useTrackpad)
        }
        keyboard()
    }
}

@Composable
private fun ScreenSwitch(
    label: String,
    on: Boolean,
    enabled: Boolean = true,
    hint: String? = null,
    toggle: (Boolean) -> Unit
) = Text(
    label,
    Modifier.clip(CircleShape).well(KodosiTheme.colors, CircleShape)
        .toggleable(on, enabled = enabled, role = Role.Switch, onValueChange = toggle)
        .semantics { if (hint != null) contentDescription = hint }
        .padding(horizontal = 10.dp, vertical = 12.dp),
    color = if (on) KodosiTheme.colors.accent else KodosiTheme.colors.inkMuted,
    maxLines = 1
)

@Composable
private fun ScreenPicture(
    feed: ScreenFeed,
    placement: Placement?,
    resting: Boolean,
    made: (ScreenSurface) -> Unit,
    update: (ScreenSurface) -> Unit
) {
    val region by feed.region.collectAsStateWithLifecycle()
    val pictureSize by feed.pictureSize.collectAsStateWithLifecycle()
    key(feed) {
        AndroidView(
            factory = { ScreenSurface(it, feed).also(made) },
            update = {
                update(it)
                it.place(placement, region, pictureSize)
                it.rest(resting)
            },
            modifier = Modifier.fillMaxSize()
        )
    }
}

/** Moves and zooms the picture for someone who may not write to the window. */
@Composable
private fun LooksOnly(feed: ScreenFeed) = Box(
    Modifier.fillMaxSize().pointerInput(feed) {
        detectTransformGestures { center, pan, scale, _ ->
            feed.move(center, center + pan, scale, size.width.toFloat(), size.height.toFloat(), density)
        }
    }
)

/** Where the pointer of the agent, of the other computer or of this phone's trackpad is. */
@Composable
private fun ScreenPointers(
    model: AppModel,
    session: String,
    feed: ScreenFeed,
    desktop: DesktopState?,
    controls: Boolean,
    trackpad: Boolean,
    placement: Placement,
    area: IntSize,
    shows: VideoShows
) {
    val marker by feed.windowMark.collectAsStateWithLifecycle()
    val phase = desktop?.phase
    val directed = phase == DesktopState.Phase.LIVE
    val point = marker?.takeIf { phase == DesktopState.Phase.AGENT || directed }
    if (point != null && shows == VideoShows.Live) {
        model.canvasSession(session)?.let { WindowPointer(it, point, placement, area, directed) }
    } else if (((desktop == null && controls) || phase == DesktopState.Phase.HUMAN) && shows.pictured) {
        ScreenPointer(feed, placement, area)
    }
    if (desktop != null && phase != DesktopState.Phase.HUMAN && trackpad) {
        ScreenPointer(feed, placement, area, aimOnly = true)
    }
}

@Composable
private fun ScreenSources(feed: ScreenFeed, modifier: Modifier) {
    val colors = KodosiTheme.colors
    val displays by feed.displays.collectAsStateWithLifecycle()
    val windows by feed.windows.collectAsStateWithLifecycle()
    val source by feed.source.collectAsStateWithLifecycle()
    var choosing by remember { mutableStateOf(false) }
    val mainDisplay = stringResource(R.string.screen_main_display)
    val numbered = displays.indices.map { index ->
        if (index == 0) mainDisplay else stringResource(R.string.screen_display, index + 1)
    }
    val shown = source
    val name = when (shown?.kind) {
        ScreenFeed.Source.Kind.DISPLAY ->
            numbered.getOrNull(displays.indexOfFirst { it.id == shown.id }) ?: mainDisplay

        ScreenFeed.Source.Kind.WINDOW ->
            windows.firstOrNull { it.id == shown.id }?.let { it.title.ifBlank { it.app } }
                ?: stringResource(R.string.screen_window)

        null -> stringResource(R.string.screen)
    }
    val chooseLabel = stringResource(R.string.screen_choose)
    Box(modifier) {
        SpacedRow(
            6.dp,
            Modifier.heightIn(min = 48.dp).widthIn(max = 280.dp).clip(CircleShape).well(colors, CircleShape)
                .clickable(role = Role.Button) { choosing = true }
                .semantics { contentDescription = chooseLabel }
                .padding(horizontal = 12.dp)
        ) {
            AppIcon(
                if (shown?.kind == ScreenFeed.Source.Kind.WINDOW) AppSymbol.WINDOW else AppSymbol.DISPLAY,
                Modifier.size(13.dp),
                tint = colors.inkMuted
            )
            OneLine(name, KodosiType.footnote, colors.ink, Modifier.weight(1f, fill = false))
            AppIcon(AppSymbol.CHEVRON_DOWN, Modifier.size(10.dp), tint = colors.inkFaint)
        }
        KodosiMenu(choosing, { choosing = false }) {
            displays.forEachIndexed { index, display ->
                Item(numbered[index]) { feed.show(ScreenFeed.Source(ScreenFeed.Source.Kind.DISPLAY, display.id)) }
            }
            windows.forEach { window ->
                Item(if (window.title.isBlank()) window.app else "${window.title} – ${window.app}") {
                    feed.show(ScreenFeed.Source(ScreenFeed.Source.Kind.WINDOW, window.id))
                }
            }
        }
    }
}

@Composable
private fun ScreenPointer(feed: ScreenFeed, placement: Placement, area: IntSize, aimOnly: Boolean = false) {
    val pointer by feed.pointer.collectAsStateWithLifecycle()
    val aiming by feed.aiming.collectAsStateWithLifecycle()
    if (feed.run != null) {
        val position = aiming ?: pointer?.takeUnless { aimOnly }?.let { Offset(it.x, it.y) } ?: return
        val spot = placement.viewPoint(position, area.width.toFloat(), area.height.toFloat())
        val clicks by feed.windowClicks.collectAsStateWithLifecycle()
        CanvasPointer(Rect(spot, Size.Zero), area, clicks = clicks)
        return
    }
    val shapes by feed.shapes.collectAsStateWithLifecycle()
    val density = LocalDensity.current
    val at = pointer ?: return
    val shape = shapes[at.shape] ?: return
    val scale = maxOf(placement.fit(area.width.toFloat(), area.height.toFloat()), SMALLEST_POINTER * density.density)
    val spot = placement.viewRect(
        FrameRegion(aiming?.x ?: at.x, aiming?.y ?: at.y, 0f, 0f),
        area.width.toFloat(),
        area.height.toFloat()
    )
    Image(
        shape.image,
        null,
        Modifier
            .offset {
                IntOffset(
                    (spot.x - shape.hotspotX * scale).roundToInt(),
                    (spot.y - shape.hotspotY * scale).roundToInt()
                )
            }
            .size(with(density) { (shape.width * scale).toDp() }, with(density) { (shape.height * scale).toDp() })
    )
}

private const val SMALLEST_POINTER = 0.6f
