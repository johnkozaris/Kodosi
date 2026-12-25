package com.kodosi.mobile.canvas.browser

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.PopupProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.BrowserTab
import com.kodosi.mobile.canvas.BrowserWindow
import com.kodosi.mobile.canvas.video.KeyboardButton
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.MenuKey
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.rememberHideKeyboard
import com.kodosi.mobile.ui.ring
import com.kodosi.mobile.ui.well

/** Back, forward and reload, the address of the page with what was visited before, and the keys of the page. */
@Composable
internal fun BrowserAddressRow(
    model: AppModel,
    feed: BrowserFeed,
    profile: String,
    address: BrowserAddress,
    addressFocus: FocusRequester,
    tab: BrowserTab?,
    view: BrowserSurface?,
    awake: Boolean,
    connected: Boolean,
    open: (String) -> Unit
) = SpacedRow(4.dp, Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp)) {
    if (!address.focused) BrowserNavigation(feed, awake)
    Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
        Box(Modifier.widthIn(max = 620.dp).fillMaxWidth()) {
            AddressField(address, addressFocus, tab, awake, open)
            VisitedPages(model, profile, address, open)
        }
    }
    if (address.focused) {
        ActionIcon(AppSymbol.CLOSE, R.string.cancel, rememberHideKeyboard())
    } else {
        val window by feed.window.collectAsStateWithLifecycle()
        val adblock = window?.adblock ?: BrowserWindow.Adblock()
        BrowserAdblockKey(
            enabled = awake,
            adblockEnabled = adblock.enabled,
            adblockPaused = adblock.enabled && adblock.paused,
            blocked = window?.tabs.orEmpty().firstOrNull { it.active }?.blocked ?: 0,
            address = tab.pageAddress,
            onChange = { allowBlocking, forSite ->
                feed.input(fields("kind" to "adblock", "enabled" to allowBlocking, "site" to forSite))
            }
        )
        KeyboardButton(view, enabled = connected)
    }
}

/** The address while a person types it, and else the site of the page with its lock. */
@Composable
private fun AddressField(
    address: BrowserAddress,
    focus: FocusRequester,
    tab: BrowserTab?,
    enabled: Boolean,
    open: (String) -> Unit
) {
    val colors = KodosiTheme.colors
    val typing = address.focused
    // The host and the lock must describe the same tab, even while navigation is pending.
    val shown = tab.pageAddress
    val site = remember(shown) { pageHost(shown, includePort = true) }
    val empty = if (typing) address.state.text.isEmpty() else shown.isEmpty()
    val label = stringResource(R.string.browser_address)
    BasicTextField(
        address.state,
        lineLimits = TextFieldLineLimits.SingleLine,
        outputTransformation = if (typing) null else OutputTransformation { replace(0, length, site ?: shown) },
        enabled = enabled || typing,
        textStyle = KodosiType.footnote.copy(color = colors.ink),
        cursorBrush = SolidColor(colors.accent),
        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).well(colors, CircleShape)
            .ring(typing, CircleShape)
            .padding(horizontal = 10.dp, vertical = 9.dp)
            .focusRequester(focus)
            .onFocusChanged { address.focus(it.isFocused, tab) }
            .semantics { contentDescription = label },
        keyboardOptions = KeyboardOptions(
            keyboardType = KeyboardType.Uri,
            autoCorrectEnabled = false,
            imeAction = ImeAction.Go
        ),
        onKeyboardAction = { open(address.state.text.toString()) },
        decorator = { input ->
            SpacedRow(7.dp) {
                val symbol = when {
                    typing -> AppSymbol.SEARCH
                    site != null && shown.startsWith("https://", true) -> AppSymbol.LOCK
                    else -> AppSymbol.WEB
                }
                AppIcon(symbol, Modifier.size(11.dp), tint = colors.inkFaint)
                Box(Modifier.weight(1f)) {
                    if (empty) Text(label, style = KodosiType.footnote, color = colors.inkMuted, maxLines = 1)
                    input()
                }
            }
        }
    )
}

/** What was visited before and fits what is typed. */
@Composable
private fun VisitedPages(model: AppModel, profile: String, address: BrowserAddress, open: (String) -> Unit) {
    val history by model.preferences.browserHistory.collectAsStateWithLifecycle()
    val focus = LocalFocusManager.current
    val query = if (address.edited) address.state.text.toString().trim() else ""
    val pages = remember(history, profile, query) {
        history.asSequence().filter { it.profile == profile }.filter {
            query.isEmpty() || it.address.contains(query, ignoreCase = true) || it.title.contains(query, true)
        }.take(6).toList()
    }
    KodosiMenu(
        address.focused && pages.isNotEmpty(),
        { focus.clearFocus() },
        Modifier.heightIn(max = 320.dp),
        PopupProperties(focusable = false)
    ) {
        pages.forEach { page -> Item(page.title, detail = page.address) { open(page.address) } }
    }
}

@Composable
private fun BrowserNavigation(feed: BrowserFeed, enabled: Boolean) {
    BoxWithConstraints {
        fun navigate(kind: String) = feed.input(fields("kind" to kind))
        if (maxWidth >= 500.dp) {
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                ActionIcon(AppSymbol.BACK, R.string.browser_back, { navigate("back") }, enabled = enabled)
                ActionIcon(AppSymbol.FORWARD, R.string.browser_forward, { navigate("forward") }, enabled = enabled)
                ActionIcon(AppSymbol.REFRESH, R.string.browser_reload, { navigate("reload") }, enabled = enabled)
            }
        } else {
            MenuKey(AppSymbol.MENU, R.string.more, enabled) {
                Item(stringResource(R.string.browser_back)) { navigate("back") }
                Item(stringResource(R.string.browser_forward)) { navigate("forward") }
                Item(stringResource(R.string.browser_reload)) { navigate("reload") }
            }
        }
    }
}
