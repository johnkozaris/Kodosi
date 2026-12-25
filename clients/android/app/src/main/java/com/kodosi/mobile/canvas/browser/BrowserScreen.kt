package com.kodosi.mobile.canvas.browser

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.PopupProperties
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.canvas.BrowserPage
import com.kodosi.mobile.canvas.BrowserTab
import com.kodosi.mobile.canvas.BrowserWindow
import com.kodosi.mobile.canvas.CanvasBrowser
import com.kodosi.mobile.canvas.CanvasTab
import com.kodosi.mobile.canvas.keepInView
import com.kodosi.mobile.canvas.screen.RESTING
import com.kodosi.mobile.canvas.video.CopiesToClipboard
import com.kodosi.mobile.canvas.video.KeyboardButton
import com.kodosi.mobile.canvas.video.VideoCover
import com.kodosi.mobile.canvas.video.VideoShows
import com.kodosi.mobile.canvas.video.VideoZoom
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.quietly
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.DarkColors
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.MenuKey
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberHideKeyboard
import com.kodosi.mobile.ui.ring
import com.kodosi.mobile.ui.well
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** What a help sheet of the browser explains. */
private enum class BrowserHelpTopic { SIGN_INS, SHARED }

/** [profile] is whose sign-ins and visited pages the browser has: those of a computer, or of a shared session alone. */
@Composable
fun BrowserScreen(
    model: AppModel,
    session: String,
    browser: CanvasBrowser,
    computer: String,
    offline: Boolean,
    profile: String,
    ask: ((String?) -> Unit)? = null
) {
    val keyboard = LocalSoftwareKeyboardController.current
    val hideKeyboard = rememberHideKeyboard()
    val feed = remember(session) { model.video.browser(session) }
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
        if (waking) quietly { model.canvas.wakeOnce(session) }
    }
    val open: (String) -> Unit = {
        if (awake) {
            feed.input(fields("kind" to "open", "address" to it))
            hideKeyboard()
            view?.requestFocus()
        }
    }
    Column(Modifier.fillMaxSize().imePadding()) {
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
        window?.downloads?.firstOrNull { !it.done }?.let { ProgressCaption(it.name) }
        BrowserPage(
            model,
            session,
            feed,
            browser,
            tab,
            offline = stringResource(R.string.computer_offline, computer).takeIf { offline },
            awake,
            connected,
            pasteTooLarge,
            Modifier.weight(1f)
        ) { view = it }
    }
    BrowserQuestions(model, session, feed, browser.ownSignIns, help, { help = null }, pasteTooLarge, ask)
}

/** The tabs of the browser, and beside them a new tab, its sound and how it signs in. */
@Composable
private fun BrowserTabs(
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

/** Back, forward and reload, the address of the page with what was visited before, and the keys of the page. */
@Composable
private fun BrowserAddressRow(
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
) {
    val colors = KodosiTheme.colors
    val focus = LocalFocusManager.current
    val hideKeyboard = rememberHideKeyboard()
    val history by model.preferences.browserHistory.collectAsStateWithLifecycle()
    val window by feed.window.collectAsStateWithLifecycle()
    val adblock = window?.adblock ?: BrowserWindow.Adblock()
    val addressFocused = address.focused
    val suggestions = if (addressFocused) {
        val query = if (address.edited) address.state.text.toString().trim() else ""
        remember(history, profile, query) {
            history.asSequence().filter { it.profile == profile }.filter {
                query.isEmpty() || it.address.contains(query, ignoreCase = true) || it.title.contains(query, true)
            }.take(6).toList()
        }
    } else {
        emptyList()
    }
    // The host and the lock must describe the same tab, even while navigation is pending.
    val currentAddress = tab.pageAddress
    val addressEmpty = if (addressFocused) address.state.text.isEmpty() else currentAddress.isEmpty()
    val site = remember(currentAddress) { pageHost(currentAddress, includePort = true) }
    SpacedRow(4.dp, Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp)) {
        if (!addressFocused) BrowserNavigation(feed, awake)
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
            Box(Modifier.widthIn(max = 620.dp).fillMaxWidth()) {
                val addressLabel = stringResource(R.string.browser_address)
                BasicTextField(
                    address.state,
                    lineLimits = TextFieldLineLimits.SingleLine,
                    outputTransformation = if (addressFocused) {
                        null
                    } else {
                        OutputTransformation { replace(0, length, site ?: currentAddress) }
                    },
                    enabled = awake || addressFocused,
                    textStyle = KodosiType.footnote.copy(color = colors.ink),
                    cursorBrush = SolidColor(colors.accent),
                    modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).well(colors, CircleShape)
                        .ring(addressFocused, CircleShape)
                        .padding(horizontal = 10.dp, vertical = 9.dp)
                        .focusRequester(addressFocus)
                        .onFocusChanged { address.focus(it.isFocused, tab) }
                        .semantics { contentDescription = addressLabel },
                    keyboardOptions = KeyboardOptions(
                        keyboardType = KeyboardType.Uri,
                        autoCorrectEnabled = false,
                        imeAction = ImeAction.Go
                    ),
                    onKeyboardAction = { open(address.state.text.toString()) },
                    decorator = { input ->
                        SpacedRow(7.dp) {
                            AppIcon(
                                if (addressFocused) {
                                    AppSymbol.SEARCH
                                } else if (site != null && currentAddress.startsWith("https://", true)) {
                                    AppSymbol.LOCK
                                } else {
                                    AppSymbol.WEB
                                },
                                Modifier.size(11.dp),
                                tint = colors.inkFaint
                            )
                            Box(Modifier.weight(1f)) {
                                if (addressEmpty) {
                                    Text(
                                        addressLabel,
                                        style = KodosiType.footnote,
                                        color = colors.inkMuted,
                                        maxLines = 1
                                    )
                                }
                                input()
                            }
                        }
                    }
                )
                KodosiMenu(
                    addressFocused && suggestions.isNotEmpty(),
                    { focus.clearFocus() },
                    Modifier.heightIn(max = 320.dp),
                    PopupProperties(focusable = false)
                ) {
                    suggestions.forEach { page -> Item(page.title, detail = page.address) { open(page.address) } }
                }
            }
        }
        if (addressFocused) {
            ActionIcon(AppSymbol.CLOSE, R.string.cancel, hideKeyboard)
        } else {
            BrowserAdblockKey(
                enabled = awake,
                adblockEnabled = adblock.enabled,
                adblockPaused = adblock.enabled && adblock.paused,
                blocked = window?.tabs.orEmpty().firstOrNull { it.active }?.blocked ?: 0,
                address = currentAddress,
                onChange = { allowBlocking, forSite ->
                    feed.input(fields("kind" to "adblock", "enabled" to allowBlocking, "site" to forSite))
                }
            )
            KeyboardButton(view, enabled = connected)
        }
    }
}

/** The page as the computer shows it, and over it what keeps it away: no connection, a browser that sleeps. */
@Composable
private fun BrowserPage(
    model: AppModel,
    session: String,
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
    val colors = KodosiTheme.colors
    val window by feed.window.collectAsStateWithLifecycle()
    val sound by feed.sound.collectAsStateWithLifecycle()
    val picture by feed.picture.collectAsStateWithLifecycle()
    val live by feed.live.collectAsStateWithLifecycle()
    val still by feed.still.collectAsStateWithLifecycle()
    val pictureSize by feed.pictureSize.collectAsStateWithLifecycle()
    val failure by feed.failure.collectAsStateWithLifecycle()
    val undecodable by feed.undecodable.collectAsStateWithLifecycle()
    var soundHint by remember(feed) { mutableStateOf(false) }
    LaunchedEffect(sound) {
        soundHint = false
        val listener = sound ?: return@LaunchedEffect
        delay(1000)
        if (listener.waiting) {
            soundHint = true
            withTimeoutOrNull(4000) { listener.awaitSound() }
            soundHint = false
        }
    }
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
        if (browser.state == CanvasBrowser.State.ASLEEP) model.act { model.canvas.wake(session) }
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
        if (shows == VideoShows.Resting && !picture && lastPicture != null) {
            Image(
                lastPicture.asImageBitmap(),
                null,
                Modifier.fillMaxSize().graphicsLayer {
                    val framing = zoom.value
                    val placement = framing.placement(
                        page.width.toFloat(),
                        page.height.toFloat(),
                        size.width,
                        size.height
                    )
                    val offset = placement?.translation(size.width, size.height) ?: Offset.Zero
                    scaleX = framing.scale
                    scaleY = framing.scale
                    translationX = offset.x
                    translationY = offset.y
                },
                contentScale = ContentScale.Fit,
                colorFilter = remember { ColorFilter.colorMatrix(ColorMatrix(RESTING.array)) }
            )
        }
        BrowserPointers(page, browser, feed, zoom.value)
        KodosiTheme(dark = true) {
            if (shows == VideoShows.Resting && (picture || still == null)) {
                Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.5f)))
            }
            VideoCover(shows, retry)
            if (soundHint && sound != null && shows == VideoShows.Live) {
                Text(
                    stringResource(R.string.browser_sound_hint),
                    modifier = Modifier.align(Alignment.TopCenter).padding(12.dp)
                        .raised(colors, RoundedCornerShape(16.dp), fill = colors.lifted)
                        .padding(horizontal = 16.dp, vertical = 9.dp),
                    style = KodosiType.footnote,
                    color = colors.ink
                )
            }
        }
    }
}

/** What the browser asks or explains: a question of the page, its menu, a file for it, and how it signs in. */
@Composable
private fun BrowserQuestions(
    model: AppModel,
    session: String,
    feed: BrowserFeed,
    ownSignIns: Boolean,
    help: BrowserHelpTopic?,
    closeHelp: () -> Unit,
    pasteTooLarge: () -> Unit,
    ask: ((String?) -> Unit)?
) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val window by feed.window.collectAsStateWithLifecycle()
    val notebook by model.notes.notebook.collectAsStateWithLifecycle()
    val selection by feed.files.state.collectAsStateWithLifecycle()
    val chooser = selection.dialog

    fun picked(files: List<Uri>) {
        scope.launch {
            feed.files.finish(files, feed::input) { file ->
                var key: String? = null
                model.runAction {
                    key = SentFiles.withCopy(context, file) {
                        model.canvas.attach(session, it.absolutePath, page = true)
                    }
                }
                key
            }
        }
    }

    val single = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { picked(listOfNotNull(it)) }
    val multiple = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), ::picked)
    window?.dialog?.let { dialog -> key(dialog.id) { BrowserPrompt(dialog, feed::input) } }
    when (help) {
        BrowserHelpTopic.SIGN_INS -> {
            val signIns = if (ownSignIns) R.string.browser_shared_explained else R.string.browser_private_sign_ins
            BrowserHelp(
                stringResource(R.string.browser_sign_in_options),
                stringResource(R.string.browser_passkey_help) + "\n\n" + stringResource(signIns),
                closeHelp
            )
        }

        BrowserHelpTopic.SHARED ->
            BrowserHelp(stringResource(R.string.shared), stringResource(R.string.browser_shared_explained), closeHelp)

        null -> {}
    }
    window?.menu?.let { menu ->
        BrowserMenu(menu, feed::input, pasteTooLarge, ask, notebook?.let { { words -> model.notes.add(words) } })
    }
    if (chooser != null) {
        BrowserFileDialog(chooser, feed.files, feed::input) {
            val picker = if (chooser.several) multiple else single
            try {
                picker.launch(arrayOf("*/*"))
            } catch (_: android.content.ActivityNotFoundException) {
                picked(emptyList())
            }
        }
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
