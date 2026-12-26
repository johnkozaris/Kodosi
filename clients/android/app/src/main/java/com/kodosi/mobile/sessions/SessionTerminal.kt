package com.kodosi.mobile.sessions

import android.content.Context
import android.net.Uri
import androidx.compose.animation.EnterExitState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.MutableState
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
import com.kodosi.mobile.canvas.rememberSessionLinks
import com.kodosi.mobile.canvas.screen.WindowControls
import com.kodosi.mobile.chat.draft.DraftPlace
import com.kodosi.mobile.chat.draft.UnsentWords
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
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.MessageComposer
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.ReconnectingNotice
import com.kodosi.mobile.ui.colors
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.rememberHideKeyboard
import com.kodosi.mobile.ui.rememberKeyboardMoves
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

/** What a person has open over the terminal of a session: its view, its composer and the keys they hold. */
@Stable
internal class TerminalDesk(val draft: TextFieldState, composerOpen: MutableState<Boolean>) {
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
internal fun rememberTerminalDesk(commands: CommandSink, sessionId: String): TerminalDesk {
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

/** Only the committed destination takes keys, without waiting for the navigation animation. */
@Composable
internal fun TakeKeys(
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

/** The terminal of a session, with what lies over it and the keys under it. */
@Composable
internal fun ColumnScope.SessionTerminal(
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
    val links = rememberSessionLinks(model, session, open = canvas)
    val wakeGate = rememberWakeGate(model.preferences)
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val openResults by model.sessions.openResults.collectAsStateWithLifecycle()
    val keyboardMoves = rememberKeyboardMoves()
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
                    it.keyboardMoves = keyboardMoves
                    it.onLink = links::open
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
