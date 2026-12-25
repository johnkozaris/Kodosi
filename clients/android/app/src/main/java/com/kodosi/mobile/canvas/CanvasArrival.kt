package com.kodosi.mobile.canvas

import android.view.accessibility.AccessibilityManager
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.BreathingDot
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.FileIcon
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.spokenAction
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay

/** The key that opens a session's canvas. A dot marks something there that the person has not seen. */
@Composable
fun CanvasKey(store: CanvasStore, session: String, open: () -> Unit) {
    val drawn by store.drawn.collectAsStateWithLifecycle()
    val news = if (drawn[session]?.fresh.isNullOrEmpty()) null else stringResource(R.string.canvas_news)
    Box {
        val spoken = Modifier.semantics { news?.let { stateDescription = it } }
        ActionIcon(AppSymbol.CANVAS, R.string.canvas, open, modifier = spoken)
        if (news != null) {
            BreathingDot(KodosiTheme.colors.glowOrange, Modifier.align(Alignment.TopEnd).padding(9.dp))
        }
    }
}

private val ARRIVAL_STAYS = 6.seconds

/**
 * What just arrived on a canvas that is not in view, as itself: its sheet and its name on a lifted capsule, under the
 * canvas key it came from. A press opens the canvas on it and a swipe sends it away. It leaves by itself after six
 * seconds, and stays while a screen reader is on.
 */
@Composable
fun BoxScope.CanvasArrival(store: CanvasStore, session: RuntimeSession, open: (String) -> Unit) {
    val news by store.news.collectAsStateWithLifecycle()
    val arrived = news[session.id]
    val reader =
        LocalContext.current.getSystemService(AccessibilityManager::class.java)?.isTouchExplorationEnabled == true
    LaunchedEffect(session.id, arrived, reader) {
        if (arrived != null && !reader) {
            delay(ARRIVAL_STAYS)
            store.told(session.id)
        }
    }
    Unfolding(arrived, Modifier.align(Alignment.TopEnd).zIndex(1f)) { key ->
        val colors = KodosiTheme.colors
        val item = session.canvas?.items?.firstOrNull { it.key == key }
        val title = when {
            item != null -> item.name

            key == CanvasPart.SCREEN.key -> stringResource(R.string.screen)

            else -> session.canvas?.browser?.tabs?.firstOrNull { it.active }?.title?.takeIf { it.isNotBlank() }
                ?: stringResource(R.string.browser)
        }
        val close = stringResource(R.string.close)
        val dismiss = { store.shut(session.id) }
        Box(
            Modifier.padding(horizontal = 8.dp).defaultMinSize(minHeight = 48.dp)
                .pointerInput(session.id) { detectDragGestures(onDragEnd = dismiss) { change, _ -> change.consume() } }
                .clickable(null, null, role = Role.Button) { open(key) }
                .semantics {
                    liveRegion = LiveRegionMode.Polite
                    customActions = listOf(spokenAction(close, dismiss))
                },
            contentAlignment = Alignment.Center
        ) {
            SpacedRow(
                8.dp,
                Modifier.height(34.dp).raised(colors, CircleShape, colors.lifted, Elevation.FLOATING)
                    .padding(start = 11.dp, end = 14.dp)
            ) {
                if (item != null) {
                    FileIcon(item.name, item.kind, 20.dp, item.missing)
                } else {
                    val symbol = if (key == CanvasPart.SCREEN.key) AppSymbol.DISPLAY else AppSymbol.BROWSER
                    AppIcon(symbol, Modifier.size(14.dp), tint = colors.inkMuted)
                }
                OneLine(
                    title,
                    KodosiType.footnote.copy(fontWeight = FontWeight.Medium),
                    colors.ink,
                    Modifier.widthIn(max = 220.dp),
                    cut = TextOverflow.MiddleEllipsis
                )
            }
        }
    }
}
