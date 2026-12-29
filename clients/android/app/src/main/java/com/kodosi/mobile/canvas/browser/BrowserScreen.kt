package com.kodosi.mobile.canvas.browser

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.BrowserTab
import com.kodosi.mobile.canvas.CanvasBrowser
import com.kodosi.mobile.canvas.video.CopiesToClipboard
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.quietly
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.rememberHideKeyboard

/**
 * [profile] is whose sign-ins and visited pages the browser has: those of a computer, or of a shared session alone.
 * [marked] lays what people drew on the page over its picture.
 */
@Composable
fun BrowserScreen(
    model: AppModel,
    session: RuntimeSession,
    browser: CanvasBrowser,
    computer: String,
    offline: Boolean,
    profile: String,
    ask: ((String?) -> Unit)? = null,
    marked: @Composable (content: @Composable () -> Unit) -> Unit = { it() }
) {
    val keyboard = LocalSoftwareKeyboardController.current
    val hideKeyboard = rememberHideKeyboard()
    val feed = remember(session.id) { model.video.browser(session.id) }
    val window by feed.window.collectAsStateWithLifecycle()
    val failure by feed.failure.collectAsStateWithLifecycle()
    val addressFocus = remember { FocusRequester() }
    var view by remember(feed) { mutableStateOf<BrowserSurface?>(null) }
    var help by remember { mutableStateOf<BrowserHelpTopic?>(null) }
    val pasteTooLarge = { model.notify(model.words.inputTooLarge) }
    val feedTabs = window?.tabs.orEmpty()
    val tabs = remember(feedTabs, browser.tabs) {
        feedTabs.map { BrowserTab(it.id, it.title, it.address, it.active) }.ifEmpty { browser.tabs }
    }
    val awake = browser.state == CanvasBrowser.State.AWAKE && browser.problem == null && !offline &&
        failure == null && window != null
    val connected = awake && window?.selection != null
    LaunchedEffect(feed, connected) {
        if (!connected) feed.stopListening()
    }
    val tab = tabs.firstOrNull { it.active }
    val address = remember(feed) { BrowserAddress(tab) }
    SideEffect(tabs, feedTabs) {
        address.follow(tab)
        feedTabs.firstOrNull { it.active && !it.loading }
            ?.let { model.preferences.browsed(profile, it.title, it.address) }
    }
    CopiesToClipboard(feed)
    LifecycleResumeEffect(feed, browser.problem) {
        feed.show(browser.problem == null)
        onPauseOrDispose {
            view?.keepStill()
            feed.show(false)
        }
    }
    val waking = browser.state == CanvasBrowser.State.ASLEEP && browser.problem == null && !offline
    LaunchedEffect(waking) {
        if (waking) quietly { model.canvas.wakeOnce(session.id) }
    }
    val open: (String) -> Unit = {
        if (awake) {
            feed.input(fields("kind" to "open", "address" to it))
            hideKeyboard()
            view?.requestFocus()
        }
    }
    // On its side the keyboard leaves room only for the page, unless the person writes an address.
    val low = compactIme() && !address.focused
    Column(Modifier.fillMaxSize().imePadding()) {
        if (!low) {
            BrowserTabs(
                feed,
                tabs,
                awake,
                connected,
                browser.ownSignIns,
                newTab = {
                    feed.input(fields("kind" to "newTab"))
                    address.newTab()
                    addressFocus.requestFocus()
                    keyboard?.show()
                },
                explain = { help = it }
            )
            BrowserAddressRow(model, feed, profile, address, addressFocus, tab, view, awake, connected, open)
        }
        window?.downloads?.firstOrNull { !it.done }?.let { ProgressCaption(it.name) }
        Box(Modifier.weight(1f)) {
            marked {
                BrowserPicture(
                    model,
                    session,
                    feed,
                    browser,
                    tab,
                    offline = stringResource(R.string.computer_offline, computer).takeIf { offline },
                    awake,
                    connected,
                    pasteTooLarge,
                    Modifier.fillMaxSize()
                ) { view = it }
            }
        }
    }
    BrowserQuestions(model, session.id, feed, browser.ownSignIns, help, { help = null }, pasteTooLarge, ask)
}
