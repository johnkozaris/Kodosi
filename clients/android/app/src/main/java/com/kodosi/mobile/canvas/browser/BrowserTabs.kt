package com.kodosi.mobile.canvas.browser

import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.BrowserTab
import com.kodosi.mobile.canvas.CanvasTab
import com.kodosi.mobile.canvas.keepInView
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.SpacedRow

/** The tabs of the browser, and beside them a new tab, its sound and how it signs in. */
@Composable
internal fun BrowserTabs(
    feed: BrowserFeed,
    tabs: List<BrowserTab>,
    awake: Boolean,
    connected: Boolean,
    ownSignIns: Boolean,
    newTab: () -> Unit,
    explain: (BrowserHelpTopic) -> Unit
) {
    val colors = KodosiTheme.colors
    val context = LocalContext.current
    val window by feed.window.collectAsStateWithLifecycle()
    val icons by feed.icons.collectAsStateWithLifecycle()
    val sound by feed.sound.collectAsStateWithLifecycle()
    val loading = window?.tabs.orEmpty().filter { it.loading }.map { it.id }
    val strip = rememberLazyListState()
    val active = tabs.indexOfFirst { it.active }
    LaunchedEffect(active, tabs.size, tabs.getOrNull(active)) {
        if (active >= 0) strip.keepInView(active)
    }
    SpacedRow(4.dp, Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp)) {
        BoxWithConstraints(Modifier.weight(1f)) {
            val tabWidth = maxWidth
            LazyRow(state = strip, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                items(tabs, key = { it.id }) { tab ->
                    CanvasTab(
                        tab.title.ifBlank { tab.url }.ifBlank { stringResource(R.string.browser) },
                        tab.active,
                        enabled = awake,
                        choose = { feed.input(fields("kind" to "tab", "id" to tab.id)) },
                        icon = {
                            val icon = icons[tab.id]
                            if (tab.id in loading) {
                                KodosiSpinner(Modifier.size(12.dp))
                            } else if (icon != null) {
                                Image(icon, null, Modifier.size(14.dp).clip(RoundedCornerShape(3.dp)))
                            } else {
                                AppIcon(AppSymbol.WEB, Modifier.size(12.dp), tint = colors.accent)
                            }
                        },
                        modifier = Modifier.widthIn(max = tabWidth),
                        close = { feed.input(fields("kind" to "closeTab", "id" to tab.id)) }
                    )
                }
            }
        }
        ActionIcon(AppSymbol.ADD, R.string.new_browser_tab, newTab, enabled = awake)
        ActionIcon(
            AppSymbol.SPEAKER,
            if (sound == null) R.string.browser_listen else R.string.browser_mute,
            { feed.toggleSound(context) },
            enabled = connected || sound != null,
            open = sound != null,
            solid = sound != null
        )
        ActionIcon(
            AppSymbol.KEY,
            R.string.browser_sign_in_options,
            { explain(BrowserHelpTopic.SIGN_INS) },
            enabled = awake
        )
        if (ownSignIns) {
            SpacedRow(
                4.dp,
                Modifier.clickable(role = Role.Button) { explain(BrowserHelpTopic.SHARED) }
                    .widthIn(max = 100.dp).heightIn(min = 48.dp).padding(horizontal = 6.dp)
            ) {
                AppIcon(AppSymbol.SHARED, Modifier.size(11.dp), tint = colors.inkMuted, solid = true)
                OneLine(stringResource(R.string.shared), KodosiType.footnote, colors.inkMuted)
            }
        }
    }
}
