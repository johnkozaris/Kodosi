package com.kodosi.mobile.canvas

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.PopupProperties
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.DarkColors
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.ReconnectingNotice
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.well
import java.text.NumberFormat
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

@Composable
fun BrowserScreen(
    model: AppModel,
    session: String,
    browser: CanvasBrowser,
    computer: String,
    offline: Boolean,
    ask: ((String?) -> Unit)? = null
) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val keyboard = LocalSoftwareKeyboardController.current
    val focus = LocalFocusManager.current
    val history by model.preferences.browserHistory.collectAsStateWithLifecycle()
    val notebook by model.notes.notebook.collectAsStateWithLifecycle()
    val feed = remember(session) { model.video.browser(session) }
    val window by feed.window.collectAsStateWithLifecycle()
    val sound by feed.sound.collectAsStateWithLifecycle()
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
    val icons by feed.icons.collectAsStateWithLifecycle()
    val picture by feed.picture.collectAsStateWithLifecycle()
    val live by feed.live.collectAsStateWithLifecycle()
    val still by feed.still.collectAsStateWithLifecycle()
    val pictureSize by feed.pictureSize.collectAsStateWithLifecycle()
    val failure by feed.failure.collectAsStateWithLifecycle()
    val undecodable by feed.undecodable.collectAsStateWithLifecycle()
    val addressFocus = remember { FocusRequester() }
    var view by remember(feed) { mutableStateOf<BrowserSurface?>(null) }
    val pasteTooLarge = { model.notify(model.words.inputTooLarge) }
    var explaining by remember { mutableStateOf(false) }
    var signInHelp by remember { mutableStateOf(false) }
    val feedTabs = window?.tabs.orEmpty()
    val tabs = remember(feedTabs, browser.tabs) {
        feedTabs.map { BrowserTab(it.id, it.title, it.address, it.active) }.ifEmpty { browser.tabs }
    }
    val awake = browser.state == "awake" && browser.problem == null && !offline &&
        failure == null && window != null
    val connected = awake && window?.selection != null
    LaunchedEffect(feed, connected) {
        if (!connected) feed.stopListening()
    }
    val adblock = window?.adblock ?: BrowserWindow.Adblock()
    val menu = window?.menu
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
    val strip = rememberLazyListState()
    val active = tabs.indexOfFirst { it.active }
    val tab = tabs.getOrNull(active)
    val address = remember(feed) { BrowserAddress(tab) }
    val addressFocused = address.focused
    val zoom = remember(feed, tab?.id, tab?.url) { mutableStateOf(VideoZoom()) }
    val page = IntSize(window?.width ?: 0, window?.height ?: 0)
    LaunchedEffect(active, tabs.size, tabs.getOrNull(active)) {
        if (active >= 0) strip.keepInView(active)
    }
    SideEffect(tabs, feedTabs) {
        address.follow(tab)
        feedTabs.firstOrNull { it.active && !it.loading }?.let { model.preferences.browsed(it.title, it.address) }
    }
    CopiesToClipboard(feed)
    LifecycleResumeEffect(feed, browser.problem) {
        feed.show(browser.problem == null)
        onPauseOrDispose {
            view?.keepStill()
            feed.show(false)
        }
    }
    val waking = browser.state == "asleep" && browser.problem == null && !offline
    LaunchedEffect(waking) {
        if (!waking) return@LaunchedEffect
        try {
            model.canvas.wakeOnce(session)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
        }
    }
    val shows = browserShows(
        offline,
        failed = failure != null || undecodable || browser.problem != null,
        getting = browser.getting != null,
        live = live && picture,
        kept = picture || still != null
    )
    val retry = {
        feed.retry()
        if (browser.state == "asleep") scope.launch { model.runAction { model.canvas.wake(session) } }
    }
    val colors = KodosiTheme.colors
    val suggestions = if (addressFocused) {
        val query = if (address.edited) address.state.text.toString().trim() else ""
        remember(history, query) {
            history.asSequence().filter {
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
    val open: (String) -> Unit = {
        if (awake) {
            feed.input(fields("kind" to "open", "address" to it))
            focus.clearFocus()
            keyboard?.hide()
            view?.requestFocus()
        }
    }
    Column(Modifier.fillMaxSize().imePadding()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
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
                                if (feedTabs.any { it.id == tab.id && it.loading }) {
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
            ActionIcon(
                AppSymbol.ADD,
                R.string.new_browser_tab,
                {
                    feed.input(fields("kind" to "newTab"))
                    address.newTab()
                    addressFocus.requestFocus()
                    keyboard?.show()
                },
                enabled = awake
            )
            ActionIcon(
                AppSymbol.SPEAKER,
                if (sound == null) R.string.browser_listen else R.string.browser_mute,
                { feed.toggleSound(context) },
                enabled = connected || sound != null,
                open = sound != null,
                solid = sound != null
            )
            ActionIcon(AppSymbol.KEY, R.string.browser_sign_in_options, { signInHelp = true }, enabled = awake)
            if (browser.ownSignIns) {
                Row(
                    Modifier.clickable(role = Role.Button) { explaining = true }
                        .widthIn(max = 100.dp).heightIn(min = 48.dp).padding(horizontal = 6.dp),
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    AppIcon(AppSymbol.SHARED, Modifier.size(11.dp), tint = colors.inkMuted, solid = true)
                    Text(
                        stringResource(R.string.shared),
                        style = KodosiType.footnote,
                        color = colors.inkMuted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
        }
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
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
                            .border(
                                1.5.dp,
                                if (addressFocused) colors.accent.copy(alpha = 0.55f) else Color.Transparent,
                                CircleShape
                            )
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
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(7.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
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
                        expanded = addressFocused && suggestions.isNotEmpty(),
                        onDismissRequest = { focus.clearFocus() },
                        modifier = Modifier.heightIn(max = 320.dp),
                        properties = PopupProperties(focusable = false)
                    ) {
                        suggestions.forEach { page ->
                            KodosiMenuItem(text = {
                                Column {
                                    Text(page.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text(
                                        page.address,
                                        style = KodosiType.caption,
                                        color = colors.inkMuted,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                }
                            }, onClick = { open(page.address) })
                        }
                    }
                }
            }
            if (addressFocused) {
                ActionIcon(AppSymbol.CLOSE, R.string.cancel, {
                    focus.clearFocus()
                    keyboard?.hide()
                })
            } else {
                BrowserAdblockKey(
                    enabled = awake,
                    adblockEnabled = adblock.enabled,
                    adblockPaused = adblock.enabled && adblock.paused,
                    blocked = feedTabs.firstOrNull { it.active }?.blocked ?: 0,
                    address = currentAddress,
                    onChange = { allowBlocking, forSite ->
                        feed.input(fields("kind" to "adblock", "enabled" to allowBlocking, "site" to forSite))
                    }
                )
                KeyboardButton(view, enabled = connected)
            }
        }
        window?.downloads?.firstOrNull { !it.done }?.let { ProgressCaption(it.name) }
        Box(Modifier.weight(1f).fillMaxWidth().clipToBounds().background(DarkColors.terminal)) {
            key(feed) {
                AndroidView(
                    factory = {
                        BrowserSurface(it, feed).also { created ->
                            created.pasteTooLarge = pasteTooLarge
                            view = created
                        }
                    },
                    update = {
                        it.interactive = shows == BrowserShows.LIVE && awake
                        it.typing = connected
                        it.show(page, pictureSize, zoom)
                    },
                    modifier = Modifier.fillMaxSize()
                )
            }
            val lastPicture = still
            if (shows == BrowserShows.RESTING && !picture && lastPicture != null) {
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
                if (shows == BrowserShows.RESTING && (picture || still == null)) {
                    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.5f)))
                }
                val fading = fade<Float>()
                AnimatedContent(
                    shows,
                    Modifier.fillMaxSize(),
                    transitionSpec = { (fadeIn(fading) togetherWith fadeOut(fading)).using(null) },
                    contentKey = {
                        it.takeUnless { shown -> shown == BrowserShows.LIVE || shown == BrowserShows.RESTING }
                    },
                    label = "browser state"
                ) { shown ->
                    when (shown) {
                        BrowserShows.OFFLINE -> VideoNote(
                            AppSymbol.OFFLINE,
                            stringResource(R.string.computer_offline, computer)
                        )

                        BrowserShows.CANT -> VideoNote(
                            AppSymbol.WARNING,
                            stringResource(R.string.browser_cant_show),
                            retry
                        )

                        BrowserShows.GETTING -> Column(
                            Modifier.fillMaxSize().padding(24.dp),
                            verticalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterVertically),
                            horizontalAlignment = Alignment.CenterHorizontally
                        ) {
                            ProgressCaption(stringResource(R.string.loading))
                            browser.getting?.let { getting ->
                                val locale = LocalConfiguration.current.locales[0]
                                val percent = remember(getting, locale) {
                                    NumberFormat.getPercentInstance(locale).format(getting / 100.0)
                                }
                                Text(percent, style = KodosiType.footnote, color = KodosiTheme.colors.inkMuted)
                            }
                        }

                        BrowserShows.OPENING -> FirstWait()

                        BrowserShows.LIVE, BrowserShows.RESTING -> Unit
                    }
                }
                if (soundHint && sound != null && shows == BrowserShows.LIVE) {
                    Text(
                        stringResource(R.string.browser_sound_hint),
                        modifier = Modifier.align(Alignment.TopCenter).padding(12.dp)
                            .raised(colors, RoundedCornerShape(16.dp), fill = colors.lifted)
                            .padding(horizontal = 16.dp, vertical = 9.dp),
                        style = KodosiType.footnote,
                        color = colors.ink
                    )
                }
                ReconnectingNotice(
                    shows == BrowserShows.RESTING,
                    Modifier.align(Alignment.TopCenter).padding(top = 10.dp),
                    patience = RECONNECTING_PATIENCE
                )
            }
        }
    }
    window?.dialog?.let { dialog -> key(dialog.id) { BrowserPrompt(dialog, feed::input) } }
    if (signInHelp) {
        val signIns = if (browser.ownSignIns) R.string.browser_shared_explained else R.string.browser_private_sign_ins
        BrowserHelp(
            stringResource(R.string.browser_sign_in_options),
            stringResource(R.string.browser_passkey_help) + "\n\n" + stringResource(signIns)
        ) { signInHelp = false }
    }
    if (explaining) {
        BrowserHelp(stringResource(R.string.shared), stringResource(R.string.browser_shared_explained)) {
            explaining = false
        }
    }
    if (menu != null) {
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
            var open by remember { mutableStateOf(false) }
            ActionIcon(AppSymbol.MENU, R.string.more, { open = true }, enabled = enabled, open = open)
            KodosiMenu(open, { open = false }) {
                for ((label, kind) in listOf(
                    R.string.browser_back to "back",
                    R.string.browser_forward to "forward",
                    R.string.browser_reload to "reload"
                )) {
                    KodosiMenuItem(text = { Text(stringResource(label)) }, onClick = {
                        open = false
                        navigate(kind)
                    })
                }
            }
        }
    }
}
