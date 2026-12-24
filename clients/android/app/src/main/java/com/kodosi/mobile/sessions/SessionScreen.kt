package com.kodosi.mobile.sessions

import android.content.Context
import android.content.res.Configuration
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.animation.EnterExitState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation3.ui.LocalNavAnimatedContentScope
import com.kodosi.mobile.AgentPictures
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.canvas.CanvasArrival
import com.kodosi.mobile.canvas.CanvasKey
import com.kodosi.mobile.canvas.WindowControls
import com.kodosi.mobile.chat.SessionChatView
import com.kodosi.mobile.people.rememberViewers
import com.kodosi.mobile.runtime.Limits
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.AvatarStack
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.MessageComposer
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.ReconnectingNotice
import com.kodosi.mobile.ui.TextEntryDialog
import com.kodosi.mobile.ui.colors
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.compactWindow
import com.kodosi.mobile.ui.rememberHideKeyboard
import com.kodosi.mobile.ui.rememberWakeGate
import com.kodosi.mobile.ui.terminalTile
import java.io.File
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun shownLook(host: TerminalLook): TerminalLook {
    val colors = KodosiTheme.colors
    return when {
        !colors.paper -> host
        colors.isDark -> TerminalLook.DARK
        else -> TerminalLook.LIGHT
    }
}

@Composable
fun SessionScreen(
    model: AppModel,
    sessionId: String,
    online: Boolean,
    foreground: LifecycleOwner?,
    back: () -> Unit,
    addFriend: () -> Unit,
    canvas: (String?) -> Unit,
    terminal: (String) -> Unit
) {
    val colors = KodosiTheme.colors
    val scope = rememberCoroutineScope()
    val session = remember(sessionId) {
        model.sessions.state.map { catalog -> catalog.sessions.firstOrNull { it.id == sessionId } }
    }.collectAsStateWithLifecycle(model.sessions.session(sessionId)).value
    val draft = rememberSaveable(sessionId, saver = TextFieldState.Saver) { TextFieldState() }
    var closingChat by remember(sessionId) { mutableStateOf(false) }
    if (session == null) {
        Column(Modifier.fillMaxSize().background(colors.surface).navigationBarsPadding()) {
            PageHeader(stringResource(R.string.sessions), back)
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                if (closingChat) {
                    ProgressCaption(stringResource(R.string.closing))
                } else {
                    EmptyState(stringResource(R.string.session_ended), symbol = AppSymbol.SESSIONS) {
                        KodosiButton(
                            stringResource(R.string.back_to_sessions),
                            onClick = back,
                            kind = ButtonKind.SECONDARY
                        )
                    }
                }
            }
        }
        return
    }
    val wakeGate = rememberWakeGate(model.preferences)
    val viewers = rememberViewers(model)
    val connection = remember(sessionId, model.commands.accountEpoch) { model.visits.visit(sessionId) } ?: return
    val state by connection.state.collectAsStateWithLifecycle()
    val keptScreen by connection.showsKeptScreen.collectAsStateWithLifecycle()
    val held = connection.interrupted.collectAsStateWithLifecycle().value
    val live = session.canControl && !session.waitsForConnection && !session.unreachable(online) &&
        !keptScreen && state == TerminalConnection.State.Rendered
    val openResults by model.sessions.openResults.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val epaper = colors.paper
    val look = shownLook(session.look)
    var view by remember { mutableStateOf<TerminalView?>(null) }
    var control by remember { mutableStateOf(false) }
    var selected by remember { mutableStateOf(false) }
    BackHandler(selected) { view?.endSelection() }
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val chatting = session.shownFace == SessionFace.CHAT
    val chatShown = chatting && session.isConnected
    var finding by rememberSaveable(sessionId, chatShown) { mutableStateOf(false) }
    var composerOpen by rememberSaveable(sessionId) { mutableStateOf(false) }
    val composing = composerOpen && held == null
    var submitting by remember(sessionId) { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    var closing by remember { mutableStateOf(false) }
    var sharing by remember { mutableStateOf(false) }
    var clipboardAnswer by remember(connection, chatShown, composing) { mutableStateOf<((String) -> Boolean)?>(null) }
    val context = LocalContext.current
    val links = com.kodosi.mobile.ui.LocalLinkOpener.current
    val keyboard = LocalSoftwareKeyboardController.current
    val hideKeyboard = rememberHideKeyboard()
    val composerFocus = remember { FocusRequester() }
    DisposableEffect(connection) { onDispose { model.visits.leave(connection) } }
    SideEffect(session) { connection.refresh() }
    // Only the committed destination takes keys, without waiting for the navigation animation.
    if (foreground != null) {
        LifecycleResumeEffect(connection, lifecycleOwner = foreground) {
            model.visits.show(connection, true)
            onPauseOrDispose {
                clipboardAnswer = null
                model.visits.show(connection, false)
            }
        }
        // Keying this to the view would clear and reclaim focus when the factory publishes it.
        LifecycleResumeEffect(connection, composing, chatShown, lifecycleOwner = foreground) {
            connection.inputFocus(!composing && !chatShown)
            val terminal = view
            terminal?.isFocusableInTouchMode = !composing && !chatShown
            val inputFocus = Runnable {
                if (composing) {
                    terminal?.clearFocus()
                    composerFocus.requestFocus()
                } else {
                    terminal?.requestFocus()
                }
            }
            if (!chatShown) terminal?.post(inputFocus)
            onPauseOrDispose {
                terminal?.removeCallbacks(inputFocus)
                terminal?.isFocusableInTouchMode = false
                terminal?.clearFocus()
            }
        }
    }

    val typing = WindowInsets.isImeVisible
    val closeComposer: () -> Unit = {
        composerOpen = false
        keyboard?.hide()
    }
    BackHandler(composing && !chatShown && !typing, onBack = closeComposer)
    val landscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    val hideHeader = if (chatShown) compactIme() else typing && landscape
    val textSize = (if (LocalConfiguration.current.smallestScreenWidthDp >= 600) 14f else 12f) + preferences.textSize
    val awake = if (preferences.keepScreenOn) Modifier.keepScreenOn() else Modifier
    Column(Modifier.fillMaxSize().then(awake).background(colors.surface).statusBarsPadding().imePadding()) {
        if (!hideHeader) {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Box(Modifier.weight(1f)) {
                    SessionHeader(
                        session,
                        online,
                        model.account::retryConnection,
                        if (composing && !chatShown) closeComposer else back,
                        rename = { renaming = true },
                        showChanges = {
                            model.sessions.showChanges(session) {
                                model.canvas.show(session.id, "files")
                                canvas(null)
                            }
                        },
                        system = session.hostDeviceId?.let { account.power[it]?.system }
                    )
                }
                if (typing && !landscape && !composing && !chatShown && held == null) {
                    ActionIcon(
                        AppSymbol.COMPOSE,
                        R.string.compose,
                        { composerOpen = true },
                        enabled = session.canControl
                    )
                }
                if (session.face != null || chatting) {
                    FaceSwitch(chatting) { shown ->
                        composerOpen = false
                        hideKeyboard()
                        model.sessions.pick(if (shown) SessionFace.CHAT else SessionFace.TERMINAL, sessionId)
                    }
                }
                val here = viewers(session)
                if (here.isNotEmpty()) {
                    AvatarStack(
                        here,
                        22.dp,
                        ring = colors.surface,
                        limit = if (compactWindow()) 2 else 3,
                        words = stringResource(R.string.here_now_named, here.joinToString { it.name })
                    )
                }
                if (session.canvas?.isEmpty == false) {
                    CanvasKey(model.canvas, sessionId) { canvas(null) }
                }
                SessionActions(
                    model,
                    session,
                    view.takeUnless { chatShown },
                    back,
                    canvas,
                    { renaming = true },
                    { sharing = true },
                    { closing = true },
                    find = if (chatShown && !session.startingChat && !closingChat &&
                        session.status != RuntimeSession.Status.CLOSING
                    ) {
                        ({ finding = true })
                    } else {
                        null
                    }
                )
            }
        }
        if (closingChat || (chatting && session.status == RuntimeSession.Status.CLOSING)) {
            ProgressCaption(stringResource(R.string.closing), Modifier.weight(1f).fillMaxWidth())
        } else if (chatShown && session.startingChat) {
            ProgressCaption(stringResource(R.string.loading), Modifier.weight(1f).fillMaxWidth())
        } else if (chatShown) {
            Box(Modifier.weight(1f).fillMaxWidth()) {
                CanvasArrival(model.canvas, session) { canvas(it) }
                SessionChatView(model, session, terminal, canvas, finding, { finding = false }, Modifier.fillMaxSize())
            }
        } else {
            Box(
                Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .padding(horizontal = 10.dp)
                    .terminalTile(colors, look = look.colors)
                    .clip(RoundedCornerShape(Radius.tile))
            ) {
                CanvasArrival(model.canvas, session) { canvas(it) }
                key(connection) {
                    AndroidView(
                        factory = { context ->
                            TerminalView(context, connection, scope, epaper).also { created ->
                                created.onControlChanged = { control = it }
                                created.onSelectionChanged = { selected = it }
                                created.onClipboardRead = { clipboardAnswer = it }
                                created.onFailure = { model.notify(model.words.didNotWork) }
                                view = created
                            }
                        },
                        onRelease = { if (view === it) view = null },
                        update = {
                            it.fontSize(textSize)
                            it.look(look)
                            it.onLink = { address -> links.open(address, session.hostName) }
                            it.onPasteFiles = { items ->
                                if (session.canControl) {
                                    model.act { pasteFiles(model, context, session, items) }
                                }
                            }
                        },
                        modifier = Modifier.fillMaxSize().padding(8.dp)
                    )
                }
                KodosiTheme(dark = look == TerminalLook.DARK) {
                    val power = session.hostDeviceId?.let { account.power[it] }
                    val cover = coverOf(session, online, state, openResults[sessionId], power, keptScreen)
                    val leaving =
                        LocalNavAnimatedContentScope.current.transition.targetState == EnterExitState.PostExit
                    val kept = remember(leaving) { cover }
                    val shown = if (leaving) kept else cover
                    CoverLayer(
                        shown as? Cover.Card,
                        connect = connection::retry,
                        reconnect = model.account::retryConnection,
                        wake = {
                            session.hostDeviceId?.let { id -> wakeGate { model.account.wakeComputer(id) } }
                        }
                    )
                    val waiting = shown == Cover.KeptScreen ||
                        (session.waitsForConnection && state == TerminalConnection.State.Rendered)
                    val notice = Modifier.align(Alignment.TopCenter).padding(10.dp)
                    ReconnectingNotice(waiting && !session.unreachable(online), notice)
                }
            }
            WindowControls(model, session)
            if (held != null) {
                InterruptedInput(connection, held, live)
            } else if (composing) {
                val inline = compactIme()
                val controls: @Composable () -> Unit = {
                    ActionIcon(AppSymbol.KEYBOARD, R.string.keyboard, {
                        composerOpen = false
                        view?.showKeyboard()
                    })
                    ActionIcon(AppSymbol.CLOSE, R.string.close, closeComposer)
                }
                MessageComposer(
                    draft,
                    submitting,
                    send = {
                        if (!submitting) {
                            val text = draft.text.toString()
                            submitting = true
                            scope.launch {
                                try {
                                    if (view?.submit(text) == true) {
                                        draft.clearText()
                                        if (composing) {
                                            composerOpen = false
                                            hideKeyboard()
                                        }
                                    }
                                } finally {
                                    submitting = false
                                }
                            }
                        }
                    },
                    enabled = live,
                    focusRequester = composerFocus,
                    leading = if (inline) controls else null
                )
                if (!inline) {
                    Row(Modifier.fillMaxWidth().navigationBarsPadding(), horizontalArrangement = Arrangement.End) {
                        controls()
                    }
                }
            } else if (typing) {
                KeyRow(view, control, look) {
                    if (landscape) {
                        ActionIcon(AppSymbol.COMPOSE, R.string.compose, { composerOpen = true })
                        ActionIcon(AppSymbol.HIDE_KEYBOARD, R.string.hide_keyboard, { keyboard?.hide() })
                        SessionActions(model, session, view, back, canvas, {
                            renaming = true
                        }, { sharing = true }, { closing = true })
                    }
                }
            } else {
                Row(
                    Modifier.fillMaxWidth().navigationBarsPadding().padding(10.dp),
                    horizontalArrangement = Arrangement.End
                ) {
                    if (session.needsUser && session.agent.isAgent && live) {
                        listOf("1", "2", "3").forEach { answer ->
                            KeyCap(answer, look = look) { view?.paste(answer, enter = true) }
                        }
                        Spacer(Modifier.weight(1f))
                    } else if (session.offersContinue) {
                        KodosiButton(
                            stringResource(R.string.continue_task),
                            onClick = {
                                model.act { model.sessions.act("session.continue", session) }
                            },
                            kind = ButtonKind.SECONDARY,
                            size = ButtonSize.SMALL
                        )
                        Spacer(Modifier.weight(1f))
                    }
                    ActionIcon(
                        AppSymbol.COMPOSE,
                        R.string.compose,
                        { composerOpen = true },
                        enabled = session.canControl
                    )
                    ActionIcon(
                        AppSymbol.KEYBOARD,
                        R.string.keyboard,
                        { view?.showKeyboard() },
                        enabled = state == TerminalConnection.State.Rendered
                    )
                }
            }
        }
    }
    clipboardAnswer?.let { answer ->
        fun reply(text: String) {
            if (!answer(text) && text.isNotEmpty()) model.notify(model.words.didNotWork)
        }
        ConfirmDialog(
            session.name,
            stringResource(R.string.clipboard_request),
            stringResource(R.string.approve),
            { clipboardAnswer = null },
            decline = { reply("") }
        ) {
            val clipboard = context.getSystemService(android.content.ClipboardManager::class.java)
            reply(clipboard.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString().orEmpty())
        }
    }
    if (renaming && session.isOwner) {
        TextEntryDialog(
            stringResource(R.string.rename),
            stringResource(R.string.name),
            session.name,
            close = { renaming = false }
        ) { model.sessions.act("session.rename", session, fields("name" to it.trim())) }
    }
    if (closing) {
        ConfirmDialog(
            stringResource(R.string.close_session),
            stringResource(R.string.close_session_message),
            stringResource(R.string.close_session),
            { closing = false },
            destructive = true
        ) {
            closingChat = chatting
            model.act {
                try {
                    model.sessions.act("session.close", session)
                } catch (error: Exception) {
                    closingChat = false
                    throw error
                }
                back()
            }
        }
    }
    if (sharing) {
        SharingSheet(model, session, dismiss = { sharing = false }, addFriend = {
            sharing = false
            addFriend()
        })
    }
}

private suspend fun pasteFiles(model: AppModel, context: Context, session: RuntimeSession, items: List<Uri>) {
    if (items.size > Limits.pastedFiles) {
        val most = Limits.pastedFiles
        throw RuntimeFailure(context.resources.getQuantityString(R.plurals.paste_too_many_files, most, most))
    }
    val files = mutableListOf<File>()
    try {
        var kind = "files"
        for (item in items) {
            files += SentFiles.copy(context, item) { file ->
                if (items.size == 1) {
                    val type = runCatching { context.contentResolver.getType(item) }.getOrNull()
                    if (type?.startsWith("image/") == true && AgentPictures.prepare(context, file)) kind = "pictures"
                }
                file
            }
        }
        // Leaving the screen may cancel preparation. Once submitted, the runtime still needs the files.
        currentCoroutineContext().ensureActive()
        withContext(NonCancellable) {
            model.sessions.act("session.paste", session, fields(kind to files.map(File::getAbsolutePath)))
        }
    } finally {
        SentFiles.discard(files)
    }
}
