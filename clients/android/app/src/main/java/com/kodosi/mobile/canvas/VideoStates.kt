package com.kodosi.mobile.canvas

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.Fading
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.ReconnectingNotice
import com.kodosi.mobile.ui.copyText
import com.kodosi.mobile.ui.well
import java.text.NumberFormat
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay

/** What a person sees where the picture of a computer goes. */
internal sealed interface VideoShows {
    data object Live : VideoShows

    /** The last picture, until the next one comes. */
    data object Resting : VideoShows

    data object Opening : VideoShows

    /** The computer still gets its browser. */
    data class Getting(val percent: Int) : VideoShows

    data class Note(val symbol: AppSymbol, val line: String, val retries: Boolean = false) : VideoShows

    val pictured: Boolean get() = this == Live || this == Resting

    companion object {
        /** [instead] stands there whatever the picture does. */
        fun of(instead: VideoShows?, live: Boolean, kept: Boolean): VideoShows = instead ?: if (live) {
            Live
        } else if (kept) {
            Resting
        } else {
            Opening
        }
    }
}

/** What covers the picture while it does not move. */
@Composable
internal fun BoxScope.VideoCover(shows: VideoShows, retry: () -> Unit) {
    Fading(
        shows,
        Modifier.fillMaxSize(),
        key = {
            if (it.pictured) {
                null
            } else if (it is VideoShows.Getting) {
                "getting"
            } else {
                it
            }
        }
    ) { shown ->
        when (shown) {
            is VideoShows.Note -> VideoNote(shown.symbol, shown.line, retry.takeIf { shown.retries })
            is VideoShows.Getting -> Getting(shown.percent)
            VideoShows.Opening -> FirstWait()
            VideoShows.Live, VideoShows.Resting -> Unit
        }
    }
    ReconnectingNotice(
        shows == VideoShows.Resting,
        Modifier.align(Alignment.TopCenter).padding(top = 10.dp),
        patience = 6.seconds
    )
}

@Composable
private fun Getting(percent: Int) {
    val locale = LocalConfiguration.current.locales[0]
    val words = remember(percent, locale) { NumberFormat.getPercentInstance(locale).format(percent / 100.0) }
    Column(
        Modifier.fillMaxSize().padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        ProgressCaption(stringResource(R.string.loading))
        Text(words, style = KodosiType.footnote, color = KodosiTheme.colors.inkMuted)
    }
}

@Composable
private fun VideoNote(symbol: AppSymbol, line: String, retry: (() -> Unit)? = null) {
    val colors = KodosiTheme.colors
    Column(
        Modifier.fillMaxSize().background(colors.terminal).padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Box(Modifier.size(44.dp).well(colors, RoundedCornerShape(13.dp)), contentAlignment = Alignment.Center) {
            AppIcon(symbol, Modifier.size(20.dp))
        }
        Text(line, style = KodosiType.headline, color = colors.ink, textAlign = TextAlign.Center)
        if (retry != null) {
            KodosiButton(
                stringResource(R.string.try_again),
                retry,
                kind = ButtonKind.SECONDARY,
                size = ButtonSize.SMALL
            )
        }
    }
}

@Composable
private fun FirstWait() {
    var long by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(FIRST_WAIT_MS)
        long = true
    }
    if (long) Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { KodosiSpinner(Modifier.size(18.dp)) }
}

@Composable
internal fun CopiesToClipboard(feed: VideoFeed) {
    val context = LocalContext.current
    LaunchedEffect(feed) {
        feed.copies.collect { context.copyText(it) }
    }
}

private const val FIRST_WAIT_MS = 500L
