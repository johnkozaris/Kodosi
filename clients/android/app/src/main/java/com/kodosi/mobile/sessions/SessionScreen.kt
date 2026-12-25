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
import androidx.compose.foundation.layout.ColumnScope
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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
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
import com.kodosi.mobile.BuildConfig.KODOSI_PASTE_MAX_FILES
import com.kodosi.mobile.R
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.canvas.CanvasArrival
import com.kodosi.mobile.canvas.CanvasKey
import com.kodosi.mobile.canvas.CanvasPart
import com.kodosi.mobile.canvas.screen.WindowControls
import com.kodosi.mobile.chat.DraftPlace
import com.kodosi.mobile.chat.SessionChatView
import com.kodosi.mobile.chat.UnsentWords
import com.kodosi.mobile.people.rememberViewers
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.terminal.InterruptedTyping
import com.kodosi.mobile.terminal.KeyCap
import com.kodosi.mobile.terminal.KeyRow
import com.kodosi.mobile.terminal.TerminalConnection
import com.kodosi.mobile.terminal.TerminalView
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

/** What the page asks the person, one thing at a time. */
private enum class SessionPrompt { RENAME, SHARE, CLOSE, LEAVE }

/** What a person has open over the terminal of a session: its view, its composer and the keys they hold. */
@Stable
private class TerminalDesk(val draft: TextFieldState, composerOpen: MutableState<Boolean>) {
    var view by mutableStateOf<TerminalView?>(null)
    var control by mutableStateOf(false)
    var selected by mutableStateOf(false)
    var composerOpen by composerOpen
    var submitting by mutableStateOf(false)

    /** The program in the terminal asks for the clipboard, and this takes the answer. */
    var clipboardAnswer by mutableStateOf<((String) -> Boolean)?>(null)
    val composerFocus = FocusRequester()
}

@Composable
private fun rememberTerminalDesk(commands: CommandSink, sessionId: String): TerminalDesk {
    val scope = rememberCoroutineScope()
    val words = remember(sessionId) { UnsentWords(commands, scope) }
    val composerOpen = rememberSaveable(sessionId) { mutableStateOf(false) }
    DisposableEffect(words) {
        words.open(DraftPlace.terminal(sessionId))
        onDispose {
            words.now()
            words.close()
        }
    }
    return remember(sessionId) { TerminalDesk(words.box, composerOpen) }
}

@Composable
fun SessionScreen(
    model: AppModel,
    sessionId: String,
    foreground: LifecycleOwner?,
    back: () -> Unit,
    addFriend: () -> Unit,
    canvas: (String?) -> Unit,
    terminal: (String) -> Unit
) {
    val session = remember(sessionId) {
        model.sessions.state.map { catalog -> catalog.sessions.firstOrNull { it.id == sessionId } }
    }.collectAsStateWithLifecycle(model.sessions.session(sessionId)).value
    var closingChat by remember(sessionId) { mutableStateOf(false) }
    if (session == null) {
        SessionGone(closingChat, back)
        return
    }
    val connection = remember(sessionId, model.commands.accountEpoch) { model.visits.visit(sessionId) } ?: return
    val desk = rememberTerminalDesk(model.commands, sessionId)
    val held = connection.interrupted.collectAsStateWithLifecycle().value
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val chatting = session.shownFace == SessionFace.CHAT
    val chatShown = chatting && session.isConnected
    val composing = desk.composerOpen && held == null
    var finding by rememberSaveable(sessionId, chatShown) { mutableStateOf(false) }
    var prompt by remember { mutableStateOf<SessionPrompt?>(null) }
    val keyboard = LocalSoftwareKeyboardController.current
    val hideKeyboard = rememberHideKeyboard()
    DisposableEffect(connection) { onDispose { model.visits.leave(connection) } }
    SideEffect(session) { connection.refresh() }
    // A question of the terminal does not outlive the view that asked it.
    LaunchedEffect(connection, chatShown, composing) { desk.clipboardAnswer = null }
    if (foreground != null) TakeKeys(model, connection, desk, composing, chatShown, foreground)
    BackHandler(desk.selected) { desk.view?.selection?.end() }

    val typing = WindowInsets.isImeVisible
    val closeComposer: () -> Unit = {
        desk.composerOpen = false
        keyboard?.hide()
    }
    BackHandler(composing && !chatShown && !typing, onBack = closeComposer)
    val landscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    val hideHeader = if (chatShown) compactIme() else typing && landscape
    val awake = if (preferences.keepScreenOn) Modifier.keepScreenOn() else Modifier
    val finds = chatShown && !session.startingChat && !closingChat &&
        session.status != RuntimeSession.Status.CLOSING
    val actions: @Composable () -> Unit = {
        SessionActions(
            model,
            session,
            desk.view.takeUnless { chatShown },
            back,
            canvas,
            { prompt = SessionPrompt.RENAME },
            { prompt = SessionPrompt.SHARE },
            { prompt = SessionPrompt.CLOSE },
            { prompt = SessionPrompt.LEAVE },
            find = if (finds) ({ finding = true }) else null
        )
    }
    Column(
        Modifier.fillMaxSize().then(awake).background(KodosiTheme.colors.surface).statusBarsPadding().imePadding()
    ) {
        if (!hideHeader) {
            SessionTopRow(
                model,
                session,
                chatting,
                composes = typing && !landscape && !composing && !chatShown && held == null,
                leave = if (composing && !chatShown) closeComposer else back,
                compose = { desk.composerOpen = true },
                pick = { chat ->
                    desk.composerOpen = false
                    hideKeyboard()
                    model.sessions.pick(if (chat) SessionFace.CHAT else SessionFace.TERMINAL, sessionId)
                },
                rename = { prompt = SessionPrompt.RENAME },
                canvas = canvas,
                actions = actions
            )
        }
        when {
            closingChat || (chatting && session.status == RuntimeSession.Status.CLOSING) ->
                ProgressCaption(stringResource(R.string.closing), Modifier.weight(1f).fillMaxWidth())

            chatShown && session.startingChat ->
                ProgressCaption(stringResource(R.string.loading), Modifier.weight(1f).fillMaxWidth())

            chatShown -> Box(Modifier.weight(1f).fillMaxWidth()) {
                CanvasArrival(model.canvas, session) { canvas(it) }
                SessionChatView(model, session, terminal, canvas, finding, { finding = false }, Modifier.fillMaxSize())
            }

            else -> SessionTerminal(
                model,
                session,
                connection,
                desk,
                held,
                composing,
                typing,
                landscape,
                closeComposer,
                canvas,
                actions
            )
        }
    }
    SessionPrompts(
        model,
        session,
        prompt,
        desk,
        dismiss = { prompt = null },
        closing = { closingChat = it },
        back = back,
        addFriend = addFriend
    )
}

@Composable
private fun SessionGone(closing: Boolean, back: () -> Unit) {
    Column(Modifier.fillMaxSize().background(KodosiTheme.colors.surface).navigationBarsPadding()) {
        PageHeader(stringResource(R.string.sessions), back)
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            if (closing) {
                ProgressCaption(stringResource(R.string.closing))
            } else {
                EmptyState(stringResource(R.string.session_ended), symbol = AppSymbol.SESSIONS) {
                    KodosiButton(stringResource(R.string.back_to_sessions), onClick = back, kind = ButtonKind.SECONDARY)
                }
            }
        }
    }
}

/** Only the committed destination takes keys, without waiting for the navigation animation. */
@Composable
private fun TakeKeys(
    model: AppModel,
    connection: TerminalConnection,
    desk: TerminalDesk,
    composing: Boolean,
    chatShown: Boolean,
    foreground: LifecycleOwner
) {
    LifecycleResumeEffect(connection, lifecycleOwner = foreground) {
        model.visits.show(connection, true)
        onPauseOrDispose {
            desk.clipboardAnswer = null
            model.visits.show(connection, false)
        }
    }
    // Keying this to the view would clear and reclaim focus when the factory publishes it.
    LifecycleResumeEffect(connection, composing, chatShown, lifecycleOwner = foreground) {
        connection.inputFocus(!composing && !chatShown)
        val terminal = desk.view
        terminal?.isFocusableInTouchMode = !composing && !chatShown
        val inputFocus = Runnable {
            if (composing) {
                terminal?.clearFocus()
                desk.composerFocus.requestFocus()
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

/** The row over a session: its name and place, its two faces, who is here, its canvas and its actions. */
@Composable
private fun SessionTopRow(
    model: AppModel,
    session: RuntimeSession,
    chatting: Boolean,
    composes: Boolean,
    leave: () -> Unit,
    compose: () -> Unit,
    pick: (chat: Boolean) -> Unit,
    rename: () -> Unit,
    canvas: (String?) -> Unit,
    actions: @Composable () -> Unit
) {
    val account by model.account.state.collectAsStateWithLifecycle()
    val here = rememberViewers(model)(session)
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Box(Modifier.weight(1f)) {
            SessionHeader(
                session,
                model.account::retryConnection,
                leave,
                rename = rename,
                showChanges = {
                    model.sessions.showChanges(session) {
                        model.canvas.show(session.id, CanvasPart.FILES)
                        canvas(null)
                    }
                },
                system = session.hostDeviceId?.let { account.power[it]?.system }
            )
        }
        if (composes) ActionIcon(AppSymbol.COMPOSE, R.string.compose, compose, enabled = session.canControl)
        if (session.face != null || chatting) FaceSwitch(chatting, pick)
        if (here.isNotEmpty()) {
            AvatarStack(
                here,
                22.dp,
                ring = KodosiTheme.colors.surface,
                limit = if (compactWindow()) 2 else 3,
                words = stringResource(R.string.here_now_named, here.joinToString { it.name })
            )
        }
        if (session.canvas?.isEmpty == false) CanvasKey(model.canvas, session.id) { canvas(null) }
        actions()
    }
}

/** The terminal of a session, with what lies over it and the keys under it. */
@Composable
private fun ColumnScope.SessionTerminal(
    model: AppModel,
    session: RuntimeSession,
    connection: TerminalConnection,
    desk: TerminalDesk,
    held: InterruptedTyping?,
    composing: Boolean,
    typing: Boolean,
    landscape: Boolean,
    closeComposer: () -> Unit,
    canvas: (String?) -> Unit,
    actions: @Composable () -> Unit
) {
    val state by connection.state.collectAsStateWithLifecycle()
    val keptScreen by connection.showsKeptScreen.collectAsStateWithLifecycle()
    val keyboard = LocalSoftwareKeyboardController.current
    val look = shownLook(session.look)
    val rendered = state == TerminalConnection.State.Rendered
    val live = session.canControl && !session.waitsForConnection && !session.unreachable &&
        !keptScreen && rendered
    TerminalBox(model, session, connection, desk, state, keptScreen, look, Modifier.weight(1f), canvas)
    WindowControls(model, session)
    when {
        held != null -> InterruptedInput(connection, held, live)

        composing -> TerminalComposer(desk, live, closeComposer)

        typing -> KeyRow(desk.view, desk.control, look) {
            if (landscape) {
                ActionIcon(AppSymbol.COMPOSE, R.string.compose, { desk.composerOpen = true })
                ActionIcon(AppSymbol.HIDE_KEYBOARD, R.string.hide_keyboard, { keyboard?.hide() })
                actions()
            }
        }

        else -> RestingKeys(model, session, desk, look, live, rendered)
    }
}

/** The view of the terminal, and over it what keeps a person from it: no connection, a computer that sleeps. */
@Composable
private fun TerminalBox(
    model: AppModel,
    session: RuntimeSession,
    connection: TerminalConnection,
    desk: TerminalDesk,
    state: TerminalConnection.State,
    keptScreen: Boolean,
    look: TerminalLook,
    modifier: Modifier,
    canvas: (String?) -> Unit
) {
    val colors = KodosiTheme.colors
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val links = com.kodosi.mobile.ui.LocalLinkOpener.current
    val wakeGate = rememberWakeGate(model.preferences)
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val openResults by model.sessions.openResults.collectAsStateWithLifecycle()
    val epaper = colors.paper
    val textSize = (if (LocalConfiguration.current.smallestScreenWidthDp >= 600) 14f else 12f) + preferences.textSize
    Box(
        modifier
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
                        created.keyboard.onControlChanged = { desk.control = it }
                        created.selection.onChanged = { desk.selected = it }
                        created.onClipboardRead = { desk.clipboardAnswer = it }
                        created.onFailure = { model.notify(model.words.didNotWork) }
                        desk.view = created
                    }
                },
                onRelease = { if (desk.view === it) desk.view = null },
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
            val cover = coverOf(session, state, openResults[session.id], power, keptScreen)
            val leaving = LocalNavAnimatedContentScope.current.transition.targetState == EnterExitState.PostExit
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
            ReconnectingNotice(waiting && !session.unreachable, notice)
        }
    }
}

/** Words for the terminal, written in a field of their own and sent as one. */
@Composable
private fun TerminalComposer(desk: TerminalDesk, live: Boolean, close: () -> Unit) {
    val scope = rememberCoroutineScope()
    val hideKeyboard = rememberHideKeyboard()
    val inline = compactIme()
    val controls: @Composable () -> Unit = {
        ActionIcon(AppSymbol.KEYBOARD, R.string.keyboard, {
            desk.composerOpen = false
            desk.view?.showKeyboard()
        })
        ActionIcon(AppSymbol.CLOSE, R.string.close, close)
    }
    MessageComposer(
        desk.draft,
        desk.submitting,
        send = {
            if (!desk.submitting) {
                val text = desk.draft.text.toString()
                desk.submitting = true
                scope.launch {
                    try {
                        if (desk.view?.submit(text) == true) {
                            desk.draft.clearText()
                            if (desk.composerOpen) {
                                desk.composerOpen = false
                                hideKeyboard()
                            }
                        }
                    } finally {
                        desk.submitting = false
                    }
                }
            }
        },
        enabled = live,
        focusRequester = desk.composerFocus,
        leading = if (inline) controls else null
    )
    if (!inline) {
        Row(Modifier.fillMaxWidth().navigationBarsPadding(), horizontalArrangement = Arrangement.End) {
            controls()
        }
    }
}

/** The keys under a terminal that nobody types into: an answer for its agent, the composer and the keyboard. */
@Composable
private fun RestingKeys(
    model: AppModel,
    session: RuntimeSession,
    desk: TerminalDesk,
    look: TerminalLook,
    live: Boolean,
    rendered: Boolean
) {
    Row(Modifier.fillMaxWidth().navigationBarsPadding().padding(10.dp), horizontalArrangement = Arrangement.End) {
        if (session.needsUser && session.agent.isAgent && live) {
            listOf("1", "2", "3").forEach { answer ->
                KeyCap(answer, look = look) { desk.view?.paste(answer, enter = true) }
            }
            Spacer(Modifier.weight(1f))
        } else if (session.offersContinue) {
            KodosiButton(
                stringResource(R.string.continue_task),
                onClick = { model.act { model.sessions.act("session.continue", session) } },
                kind = ButtonKind.SECONDARY,
                size = ButtonSize.SMALL
            )
            Spacer(Modifier.weight(1f))
        }
        ActionIcon(AppSymbol.COMPOSE, R.string.compose, { desk.composerOpen = true }, enabled = session.canControl)
        ActionIcon(AppSymbol.KEYBOARD, R.string.keyboard, { desk.view?.showKeyboard() }, enabled = rendered)
    }
}

/** The questions of the page: the clipboard for a program, a new name, the end of the session, who may use it. */
@Composable
private fun SessionPrompts(
    model: AppModel,
    session: RuntimeSession,
    prompt: SessionPrompt?,
    desk: TerminalDesk,
    dismiss: () -> Unit,
    closing: (chat: Boolean) -> Unit,
    back: () -> Unit,
    addFriend: () -> Unit
) {
    val context = LocalContext.current
    desk.clipboardAnswer?.let { answer ->
        fun reply(text: String) {
            if (!answer(text) && text.isNotEmpty()) model.notify(model.words.didNotWork)
        }
        ConfirmDialog(
            stringResource(R.string.clipboard_title),
            stringResource(R.string.clipboard_request, session.name),
            stringResource(R.string.allow),
            { desk.clipboardAnswer = null },
            decline = { reply("") }
        ) {
            val clipboard = context.getSystemService(android.content.ClipboardManager::class.java)
            reply(clipboard.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString().orEmpty())
        }
    }
    when (prompt) {
        SessionPrompt.RENAME -> if (session.isOwner) {
            TextEntryDialog(
                stringResource(R.string.rename),
                stringResource(R.string.name),
                session.name,
                close = dismiss
            ) { model.sessions.act("session.rename", session, fields("name" to it.trim())) }
        }

        SessionPrompt.CLOSE -> ConfirmDialog(
            stringResource(R.string.close_title, session.name),
            stringResource(R.string.close_session_message),
            stringResource(R.string.close_session),
            dismiss,
            destructive = true
        ) {
            closing(session.shownFace == SessionFace.CHAT)
            model.act {
                try {
                    model.sessions.act("session.close", session)
                } catch (error: Exception) {
                    closing(false)
                    throw error
                }
                back()
            }
        }

        SessionPrompt.LEAVE -> ConfirmDialog(
            stringResource(R.string.leave_title, session.name),
            stringResource(R.string.leave_session_message),
            stringResource(R.string.leave_session),
            dismiss,
            destructive = true
        ) {
            model.act {
                model.sessions.act("session.leave", session)
                back()
            }
        }

        SessionPrompt.SHARE -> SharingSheet(model, session, dismiss = dismiss, addFriend = {
            dismiss()
            addFriend()
        })

        null -> {}
    }
}

private suspend fun pasteFiles(model: AppModel, context: Context, session: RuntimeSession, items: List<Uri>) {
    if (items.size > KODOSI_PASTE_MAX_FILES) {
        val most = KODOSI_PASTE_MAX_FILES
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
