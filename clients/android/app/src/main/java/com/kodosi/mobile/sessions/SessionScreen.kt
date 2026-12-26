package com.kodosi.mobile.sessions

import android.content.res.Configuration
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.CanvasArrival
import com.kodosi.mobile.chat.SessionChatView
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.colors
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.rememberHideKeyboard
import kotlinx.coroutines.flow.map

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
            ask = { prompt = it },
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
                ConnectionNotice(
                    session,
                    session.waitsForConnection,
                    model.account::retryConnection,
                    Modifier.align(Alignment.TopCenter).padding(10.dp)
                )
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
                EmptyState(stringResource(R.string.session_unavailable), symbol = AppSymbol.SESSIONS) {
                    KodosiButton(stringResource(R.string.back_to_sessions), onClick = back, kind = ButtonKind.SECONDARY)
                }
            }
        }
    }
}
