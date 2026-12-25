package com.kodosi.mobile.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.SnackbarData
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.dismiss
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.SessionSign
import kotlin.time.Duration
import kotlinx.coroutines.delay

@Composable
fun KodosiNotice(data: SnackbarData) {
    val colors = KodosiTheme.colors
    SpacedRow(
        10.dp,
        Modifier.padding(16.dp).widthIn(max = 560.dp).fillMaxWidth()
            .raised(colors, RoundedCornerShape(Radius.lg), elevation = Elevation.FLOATING)
            .semantics { liveRegion = LiveRegionMode.Polite }
            .padding(start = 16.dp, end = 8.dp, top = 10.dp, bottom = 10.dp)
    ) {
        Text(data.visuals.message, Modifier.weight(1f), style = KodosiType.callout, color = colors.ink)
        data.visuals.actionLabel?.let { label ->
            KodosiTextButton(label, onClick = data::performAction)
        }
        ActionIcon(AppSymbol.CLOSE, R.string.close, data::dismiss)
    }
}

@Composable
fun ProgressCaption(text: String, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
        modifier = modifier.semantics(mergeDescendants = true) {}
    ) {
        KodosiSpinner(Modifier.size(16.dp))
        Spacer(Modifier.width(10.dp))
        Text(text, style = KodosiType.callout, color = colors.inkMuted)
    }
}

/** A spinner for a wait that is mostly over before a person sees it. */
@Composable
internal fun LateSpinner() {
    var late by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(500)
        late = true
    }
    if (late) KodosiSpinner(Modifier.size(18.dp))
}

@Composable
fun ReconnectingNotice(shown: Boolean, modifier: Modifier = Modifier, patience: Duration = Duration.ZERO) {
    val colors = KodosiTheme.colors
    val presence by animateFloatAsState(if (shown) 1f else 0f, snappy(), label = "reconnecting")
    var waited by remember { mutableStateOf(false) }
    LaunchedEffect(shown) {
        waited = false
        if (shown) {
            delay(patience)
            waited = true
        }
    }
    if (presence <= 0f || (!shown && patience > Duration.ZERO)) return
    val worded = waited || patience <= Duration.ZERO
    val shape = RoundedCornerShape(percent = 50)
    SpacedRow(
        8.dp,
        modifier
            .graphicsLayer {
                alpha = presence.coerceIn(0f, 1f)
                translationY = (presence - 1f) * 8.dp.toPx()
            }
            .then(
                if (worded) {
                    Modifier.raised(
                        colors,
                        shape,
                        fill = colors.lifted,
                        elevation = Elevation.FLOATING
                    )
                } else {
                    Modifier
                }
            )
            .padding(start = 12.dp, top = 8.dp, end = if (worded) 14.dp else 12.dp, bottom = 8.dp)
            .semantics { liveRegion = LiveRegionMode.Polite }
    ) {
        BreathingDot(colors.glowOrange)
        if (worded) Text(stringResource(R.string.reconnecting), style = KodosiType.footnote, color = colors.ink)
    }
}

@Composable
fun ErrorNote(message: String, modifier: Modifier = Modifier, action: (@Composable () -> Unit)? = null) {
    val colors = KodosiTheme.colors
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = modifier
            .raised(colors, RoundedCornerShape(Radius.md))
            .padding(horizontal = 14.dp, vertical = 10.dp)
    ) {
        StatusSign(SessionSign.FAILED, size = 14.dp)
        Spacer(Modifier.width(10.dp))
        Text(message, style = KodosiType.footnote, color = colors.ink, modifier = Modifier.weight(1f))
        if (action != null) {
            Spacer(Modifier.width(8.dp))
            action()
        }
    }
}

@Composable
fun OfflineNote(retry: () -> Unit, modifier: Modifier = Modifier) {
    SpacedRow(8.dp, modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
        Text(
            stringResource(R.string.offline),
            Modifier.weight(1f),
            style = KodosiType.footnote,
            color = KodosiTheme.colors.inkMuted
        )
        KodosiTextButton(stringResource(R.string.try_again), onClick = retry)
    }
}

@Composable
fun EmptyState(
    title: String,
    detail: String? = null,
    symbol: AppSymbol = AppSymbol.PROJECTS,
    action: @Composable () -> Unit = {}
) {
    val colors = KodosiTheme.colors
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 48.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        AppIcon(symbol, modifier = Modifier.size(36.dp), tint = colors.accent)
        Text(title, style = KodosiType.headline, color = colors.ink, textAlign = TextAlign.Center)
        if (detail !=
            null
        ) {
            Text(detail, style = KodosiType.callout, color = colors.inkMuted, textAlign = TextAlign.Center)
        }
        action()
    }
}
