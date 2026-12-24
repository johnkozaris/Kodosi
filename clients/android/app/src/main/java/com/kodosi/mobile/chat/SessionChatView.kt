package com.kodosi.mobile.chat

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.canvas.screen.WindowControls
import com.kodosi.mobile.launcher.AgentSettingsSection
import com.kodosi.mobile.launcher.changesAgent
import com.kodosi.mobile.launcher.rememberAgentModels
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionFace
import com.kodosi.mobile.talk.rememberChatTalk
import com.kodosi.mobile.ui.LinkOpener
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.WhileResumed
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.compactWindow
import com.kodosi.mobile.ui.rememberHideKeyboard

@Composable
fun SessionChatView(
    model: AppModel,
    session: RuntimeSession,
    openSession: (String) -> Unit,
    openCanvas: (String) -> Unit,
    finding: Boolean,
    closeFind: () -> Unit,
    modifier: Modifier = Modifier
) {
    val account by model.account.state.collectAsStateWithLifecycle()
    val chat = rememberSessionChat(model, account.userId, session)
    val view by chat.view.collectAsStateWithLifecycle()
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val opening by rememberUpdatedState(openSession)
    val sessionIds = remember(catalog.sessions) { catalog.sessions.mapTo(mutableSetOf()) { it.id } }
    val terminals = remember(view.peers, sessionIds) {
        MentionSessions(view.peers, sessionIds) { opening(it) }
    }
    WhileResumed(chat) { chat.watch() }
    val draft = chat.field(view)
    val haptics = LocalHapticFeedback.current
    val hideKeyboard = rememberHideKeyboard()
    val target = view.target
    val destination = target?.destination
    var previous by rememberSaveable { mutableStateOf(destination) }
    val switched = destination != null && previous != null && previous != destination
    LaunchedEffect(destination) {
        if (switched && finding) closeFind()
        if (destination != null) previous = destination
    }
    var sent by remember(chat, destination) { mutableIntStateOf(0) }
    var viewing by remember(chat, destination) { mutableStateOf<String?>(null) }
    val pictureSource = remember(chat, destination) {
        ChatPictureSource(chat) { picture ->
            hideKeyboard()
            viewing = picture.name
        }
    }
    val ask = view.question?.id
    var seen by remember { mutableStateOf(ask) }
    LaunchedEffect(ask) {
        if (ask != null && ask != seen) {
            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
            if (draft.text.isBlank()) hideKeyboard()
        }
        seen = ask
    }
    val agentModels = rememberAgentModels(model, session, load = session.agent.isAgent)
    val opener = rememberChatLinks(session, openCanvas)
    val shownFiles = remember(session.canvas?.items) {
        session.canvas?.items.orEmpty().filter { it.available }.map { it.key }
    }
    val compact = compactWindow()
    WhileResumed(chat, destination, compact) {
        chat.submitted.collect { sentTo ->
            if (sentTo == destination && chat.view.value.chat?.destination == sentTo) {
                sent++
                haptics.performHapticFeedback(HapticFeedbackType.Confirm)
                if (compact && chat.field().text.isEmpty()) hideKeyboard()
            }
        }
    }
    val talk = rememberChatTalk(chat, session, view)
    CompositionLocalProvider(
        LocalLinkOpener provides opener,
        LocalProseFolder provides view.facts.folder,
        LocalProseShown provides shownFiles,
        LocalDraftActions provides remember(chat, destination, talk) {
            destination?.let { chat.messageActions(it) { talk.on } }
        }.takeIf { view.canWriteMessage && !talk.on },
        LocalChatPictures provides pictureSource,
        LocalChatWritings provides remember(chat) { { id: String -> chat.writing(id) } }
    ) {
        Box(modifier.semantics { testTagsAsResourceId = true }, contentAlignment = Alignment.TopCenter) {
            Column(Modifier.widthIn(max = 760.dp).fillMaxSize()) {
                val writer = AgentKind.of(view.facts.agent).takeIf { it.isAgent } ?: session.agent
                key(destination) {
                    ChatThread(
                        view,
                        writer,
                        account.userId,
                        sent,
                        terminals,
                        hideKeyboard,
                        openFile = { key ->
                            val current = model.sessions.state.value.sessions.firstOrNull {
                                it.id == session.id && it.incarnationId == session.incarnationId
                            }
                            if (current?.canvas?.availableFile(key) != null) {
                                openCanvas(key)
                            }
                        },
                        finding = finding && !switched,
                        closeFind = {
                            hideKeyboard()
                            closeFind()
                        },
                        modifier = Modifier.weight(1f).fillMaxWidth()
                    )
                }
                WindowControls(model, session, microphoneBusy = talk.on)
                if (finding && compactIme() && !talk.on) {
                    if (chat.focusDraft) LaunchedEffect(Unit) { closeFind() }
                    return@Column
                }
                ChatDock(
                    chat,
                    view,
                    writer,
                    draft,
                    talk,
                    agentModels.catalog,
                    send = { chat.submit(target) },
                    handOff = { peer ->
                        chat.handOff(peer).also { handed ->
                            if (handed) {
                                sent++
                                haptics.performHapticFeedback(HapticFeedbackType.Confirm)
                            }
                        }
                    },
                    showTerminal = {
                        hideKeyboard()
                        model.sessions.pick(SessionFace.TERMINAL, session.id)
                    },
                    changesAgent = session.changesAgent(),
                    goOn = if (session.offersContinue) {
                        { model.act { model.sessions.act("session.continue", session) } }
                    } else {
                        null
                    }
                ) { AgentSettingsSection(model, session) }
            }
        }
    }
    viewing?.let { start ->
        val viewed = remember(view.items, view.queued) { viewedPictures(view.items, view.queued) }
        key(start) { PictureViewer(chat, viewed, start) { viewing = null } }
    }
}

/** The chat of a session, with the message that the person wrote before the page went away. */
@Composable
private fun rememberSessionChat(model: AppModel, user: String?, session: RuntimeSession): SessionChat =
    key(user, session.id, session.ownerUserId, session.hostDeviceId) {
        val current = model.chats.chat(session.id)
        rememberSaveable(
            current,
            saver = Saver<SessionChat, String>(
                save = { it.savedMessage()?.let { message -> RuntimeJson.encodeToString(message) } },
                restore = { current.apply { restore(RuntimeJson.decodeFromString<ChatDraft.Saved>(it)) } }
            )
        ) { current.apply { restore(null) } }
    }

/** A link of the chat shows on the canvas when it is there, and otherwise opens for the session's computer. */
@Composable
private fun rememberChatLinks(session: RuntimeSession, openCanvas: (String) -> Unit): LinkOpener {
    val links = LocalLinkOpener.current
    val canvas by rememberUpdatedState(session.canvas)
    val showing by rememberUpdatedState(openCanvas)
    return remember(links, session.hostName) {
        LinkOpener { address, _ ->
            val shown = canvas?.shownAt(address)
            if (shown != null) showing(shown) else links.open(address, session.hostName)
        }
    }
}

internal fun SessionChat.messageActions(destination: String, talking: () -> Boolean): DraftActions =
    DraftActions(draft.words) { words ->
        val current = view.value
        if (current.canWriteMessage && current.chat?.destination == destination &&
            !talking()
        ) {
            write(words)
        }
    }

internal class DraftActions(private val draft: TextFieldState, private val write: (String) -> Unit) {
    val empty: Boolean get() = draft.text.isEmpty()

    fun quote(words: String) {
        val quote = words.lineSequence().joinToString("\n") { "> $it" }
        write((if (empty) "" else "\n\n") + quote + "\n\n")
    }

    fun reuse(words: String) {
        if (empty) write(words)
    }
}

internal val LocalDraftActions = compositionLocalOf<DraftActions?> { null }

internal val LocalChatWritings = staticCompositionLocalOf<(String) -> ChatWriting?> { { null } }
