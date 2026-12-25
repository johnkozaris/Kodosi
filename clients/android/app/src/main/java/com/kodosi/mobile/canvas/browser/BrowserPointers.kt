package com.kodosi.mobile.canvas.browser

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.animateOffsetAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.canvas.CanvasBrowser
import com.kodosi.mobile.canvas.screen.CanvasPointer
import com.kodosi.mobile.canvas.video.VideoZoom
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.personTint
import com.kodosi.mobile.ui.reducedMotion
import com.kodosi.mobile.ui.snappy
import kotlinx.coroutines.delay

@Composable
internal fun BrowserPointers(page: IntSize, browser: CanvasBrowser, feed: BrowserFeed, zoom: VideoZoom) {
    BoxWithConstraints(Modifier.fillMaxSize().clearAndSetSemantics {}) {
        val area = IntSize(constraints.maxWidth, constraints.maxHeight)
        val placement = zoom.placement(
            page.width.toFloat(),
            page.height.toFloat(),
            area.width.toFloat(),
            area.height.toFloat()
        ) ?: return@BoxWithConstraints
        val project: (Offset) -> Offset = { placement.viewPoint(it, area.width.toFloat(), area.height.toFloat()) }
        key(feed) { HumanPointers(feed, area, project) }
        AgentHighlight(browser, feed, area, project)
        AgentPointer(browser, feed, area, project)
    }
}

@Composable
private fun HumanPointers(feed: BrowserFeed, area: IntSize, project: (Offset) -> Offset) {
    val pointers by feed.pointers.collectAsStateWithLifecycle()
    for ((viewer, pointer) in pointers) {
        val x = pointer.x.toFloat()
        val y = pointer.y.toFloat()
        if (!x.isFinite() || !y.isFinite()) continue
        key(viewer) {
            val tint = personTint(pointer.person)
            val name = pointer.name.take(80)
            val point by animateOffsetAsState(
                Offset(x, y),
                if (reducedMotion() || KodosiTheme.colors.paper) snap() else tween(33, easing = LinearEasing),
                label = "person pointer"
            )
            CanvasPointer(Rect(project(point), Size.Zero), area, color = tint) {
                if (name.isNotBlank()) {
                    OneLine(
                        name,
                        KodosiType.caption,
                        Color.White,
                        Modifier.background(tint, CircleShape).padding(horizontal = 5.dp, vertical = 1.dp)
                    )
                }
            }
        }
    }
}

@Composable
private fun AgentPointer(browser: CanvasBrowser, feed: BrowserFeed, area: IntSize, project: (Offset) -> Offset) {
    val touches by feed.touches.collectAsStateWithLifecycle()
    val address = browser.tabs.firstOrNull { it.active }?.url
    var lastTouch by remember { mutableLongStateOf(touches) }
    var lastAddress by remember { mutableStateOf(address) }
    var shown by remember { mutableStateOf<CanvasBrowser.Doing?>(null) }
    var clicks by remember { mutableIntStateOf(0) }
    LaunchedEffect(browser.doing, browser.highlight != null, touches, address) {
        if (touches != lastTouch || address != lastAddress || browser.highlight != null) {
            shown = null
        } else {
            browser.doing?.takeIf { it.point != null }?.let {
                if (it != shown) {
                    shown = it
                    if (it.kind == CanvasBrowser.Doing.Kind.CLICK) clicks++
                }
            }
        }
        lastTouch = touches
        lastAddress = address
        if (browser.doing == null) {
            delay(1000)
            shown = null
        }
    }
    val action = shown ?: return
    val point = action.point ?: return
    val source by animateOffsetAsState(
        Offset(point.x.toFloat(), point.y.toFloat()),
        snappy(),
        label = "agent pointer"
    )
    val kind = AgentKind.named(action.agent)
    CanvasPointer(
        Rect(project(source), Size.Zero),
        area,
        clicks = if (action.kind == CanvasBrowser.Doing.Kind.CLICK) clicks else 0,
        pressed = browser.doing?.kind == CanvasBrowser.Doing.Kind.CLICK
    ) {
        AgentMark(
            kind,
            18.dp,
            activity = if (browser.doing == null) MarkActivity.AWAKE else MarkActivity.WORKING
        )
    }
}

@Composable
private fun AgentHighlight(browser: CanvasBrowser, feed: BrowserFeed, area: IntSize, project: (Offset) -> Offset) {
    val touches by feed.touches.collectAsStateWithLifecycle()
    val dismissed by feed.dismissedHighlight.collectAsStateWithLifecycle()
    var lastTouch by remember { mutableLongStateOf(touches) }
    var shown by remember { mutableStateOf<CanvasBrowser.Highlight?>(null) }
    var lastVisible by remember { mutableStateOf<CanvasBrowser.Highlight?>(null) }
    LaunchedEffect(browser.highlight, touches, dismissed) {
        if (touches != lastTouch) {
            shown?.at?.let(feed::dismissHighlight)
            shown = null
        } else {
            shown = browser.highlight?.takeIf { it.at != dismissed }
        }
        if (shown != null) lastVisible = shown
        lastTouch = touches
    }
    val alpha by animateFloatAsState(
        if (shown != null) 1f else 0f,
        fade(),
        label = "highlight fade"
    )
    val active = shown ?: lastVisible.takeIf { alpha > 0.01f } ?: return
    if (active.width <= 0 || active.height <= 0) return
    val motion = snappy<Offset>()
    val origin by animateOffsetAsState(
        Offset(active.x.toFloat(), active.y.toFloat()),
        motion,
        label = "highlight pos"
    )
    val size by animateOffsetAsState(
        Offset(active.width.toFloat(), active.height.toFloat()),
        motion,
        label = "highlight size"
    )
    val topLeft = project(origin)
    val bottomRight = project(origin + size)
    if (bottomRight.x <= 0 || bottomRight.y <= 0 || topLeft.x >= area.width || topLeft.y >= area.height) return
    val kind = AgentKind.named(active.agent)
    Box(Modifier.fillMaxSize().graphicsLayer { this.alpha = alpha }) {
        CanvasPointer(Rect(topLeft, bottomRight), area, pointing = true) {
            AgentMark(kind, 18.dp)
        }
    }
}
