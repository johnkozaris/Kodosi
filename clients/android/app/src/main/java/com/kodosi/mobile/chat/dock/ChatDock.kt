package com.kodosi.mobile.chat.dock

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.AskBody
import com.kodosi.mobile.chat.ChatCommand
import com.kodosi.mobile.chat.ChatControl
import com.kodosi.mobile.chat.ChatPeer
import com.kodosi.mobile.chat.ChatReply
import com.kodosi.mobile.chat.ChatState
import com.kodosi.mobile.chat.ChatView
import com.kodosi.mobile.chat.SessionChat
import com.kodosi.mobile.chat.TaskState
import com.kodosi.mobile.chat.draft.ChatDraft
import com.kodosi.mobile.launcher.AgentModels
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.SessionSign
import com.kodosi.mobile.talk.ChatTalk
import com.kodosi.mobile.talk.TalkBar
import com.kodosi.mobile.talk.TalkBubble
import com.kodosi.mobile.talk.TalkNote
import com.kodosi.mobile.talk.TalkNoteLine
import com.kodosi.mobile.talk.TalkStart
import com.kodosi.mobile.talk.rememberTalkStart
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.Fading
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.MessageComposer
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.agentLabel
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.reducedMotion
import com.kodosi.mobile.ui.rememberHideKeyboard
import com.kodosi.mobile.ui.snappy

/**
 * What stands under a chat's thread: what goes on, the question of the agent, problems and suggestions, and the box to
 * write in.
 */
@Composable
internal fun ChatDock(
    chat: SessionChat,
    view: ChatView,
    agent: AgentKind,
    draft: TextFieldState,
    talk: ChatTalk,
    models: AgentModels?,
    send: () -> Boolean,
    handOff: (ChatPeer) -> Boolean,
    showTerminal: () -> Unit,
    changesAgent: Boolean,
    goOn: (() -> Unit)?,
    agentMenu: @Composable () -> Unit
) {
    val hideKeyboard = rememberHideKeyboard()
    var control by remember { mutableStateOf<ChatControl?>(null) }

    /** Opens what the words in the box name, instead of sending them. */
    fun opens(named: ChatControl?): Boolean {
        if (named == null || !chat.draft.opens(named, view, changesAgent)) return false
        draft.clearText()
        hideKeyboard()
        control = named
        return true
    }
    val startTalk = key(talk) {
        rememberTalkStart({ talk.note = TalkNote.MICROPHONE }) {
            if (view.canCompose && !chat.draft.sending) talk.start()
        }
    }
    LaunchedEffect(chat.focusDraft, talk) {
        if (chat.focusDraft) talk.end()
    }
    val attachments = rememberDockAttachments(chat.draft.attachments, chat.scope)
    val refused = stringResource(R.string.did_not_work)
    val sendDraft = send@{
        if (talk.on || view.target != chat.view.value.target) return@send
        if (opens(view.control(draft.text.toString()))) return@send
        val sent = send()
        if (view.answering == null) attachments.refusal = if (sent) null else refused
    }
    val away = view.chat != null && view.state == ChatState.AWAY
    val compact = compactIme()

    // A phone on its side has no room for both, the form that a person fills in and the message box.
    var filling by remember { mutableStateOf(false) }
    DockLayout(
        asking = view.question != null,
        above = { key(chat) { DockActivity(chat, view, agent, showTerminal) } },
        card = {
            Box(Modifier.onFocusChanged { filling = it.hasFocus }) {
                DockQuestion(chat, view, agent, goOn, showTerminal)
            }
        },
        notices = {
            DockProblems(chat, view, attachments)
            if (!away) {
                DockSuggestions(chat, view, draft, handOff) { command ->
                    val taken = view.canWriteMessage && !chat.draft.literal && command in view.commands
                    if (taken && !opens(command.opens)) draft.setTextAndPlaceCursorAtEnd("/${command.name} ")
                }
                TalkNoteLine(talk.note, startTalk) { talk.note = null }
                TalkBubble(talk, if (talk.on) draft.text.toString() else "") { chat.focusDraft = true }
                if (view.answering == null && compact && !talk.on) attachments.Preview()
            }
        },
        below = {
            if (away) {
                NoAgent()
            } else if (!compact || !filling) {
                DockComposer(chat, view, agent, draft, talk, startTalk, attachments, compact, sendDraft) {
                    ChatFactKeys(
                        view.facts,
                        models,
                        changesAgent,
                        FactsMenus(control, { control = it }, agentMenu),
                        if (view.offersSettings) ({ control = ChatControl.SETTINGS }) else null
                    )
                }
                if (control == ChatControl.SETTINGS) ChatSettingsSheet(chat, view.settings) { control = null }
            }
        }
    )
}

/** Whether a command opens this [control]. It takes the place of a message, so there must be nothing else to send. */
private fun ChatDraft.opens(control: ChatControl, view: ChatView, changesAgent: Boolean): Boolean {
    val alone = !literal && attachments.items.isEmpty() && attachments.preparing == 0 && missingFiles.isEmpty()
    if (!view.canWriteMessage || !alone) return false
    return when (control) {
        ChatControl.MODEL -> changesAgent && view.facts.model != null
        ChatControl.USAGE -> view.facts.hasUsage
        ChatControl.SETTINGS -> view.offersSettings
    }
}

@Composable
private fun DockLayout(
    asking: Boolean,
    above: @Composable () -> Unit,
    card: @Composable () -> Unit,
    notices: @Composable () -> Unit,
    below: @Composable () -> Unit
) {
    val details: @Composable () -> Unit = {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState())) { notices() }
    }
    Layout(contents = listOf(above, card, details, below)) { (tops, cards, messages, bottoms), constraints ->
        val free = Constraints(maxWidth = constraints.maxWidth, maxHeight = constraints.maxHeight)
        val bottom = bottoms.map { it.measure(free) }
        val space = (constraints.maxHeight - bottom.sumOf { it.height }).coerceAtLeast(0)
        val noticeRoom = (space - ThreadKeeps.roundToPx()).coerceAtLeast(48.dp.roundToPx()).coerceAtMost(space)
        val notice = messages.single().measure(free.copy(maxHeight = noticeRoom))
        val available = space - notice.height
        val activity = (available * if (asking) 0.22f else 0.4f).toInt()
            .coerceIn(48.dp.roundToPx(), 220.dp.roundToPx()).coerceAtMost(available)
        val top = tops.map { it.measure(free.copy(maxHeight = activity)) }
        val remaining = available - top.sumOf { it.height }
        val room = if (constraints.hasBoundedHeight) {
            (remaining - ThreadKeeps.roundToPx()).coerceAtLeast(CardKeeps.roundToPx()).coerceAtMost(remaining)
        } else {
            Constraints.Infinity
        }
        val middle = cards.map { it.measure(free.copy(maxHeight = room)) }
        val placed = top + middle + notice + bottom
        layout(constraints.maxWidth, placed.sumOf { it.height }) {
            var y = 0
            placed.forEach {
                it.placeRelative(0, y)
                y += it.height
            }
        }
    }
}

private val ThreadKeeps = 72.dp

/** Room for the head of a question, some lines of it and a row of keys. */
private val CardKeeps = 192.dp

/** The tasks of the agent, its helpers, and the messages that wait for it. */
@Composable
private fun DockActivity(chat: SessionChat, view: ChatView, agent: AgentKind, showTerminal: () -> Unit) {
    val tasks = view.tasks.takeIf { list -> list.any { it.state != TaskState.DONE } }
    val waiting = view.queued.filterNot { it.starting }
    val list = rememberLazyListState(initialFirstVisibleItemIndex = waiting.size)
    val following = !list.canScrollForward && !list.isScrollInProgress
    LaunchedEffect(waiting.lastOrNull()?.id) {
        if (following && waiting.isNotEmpty()) list.requestScrollToItem(waiting.size)
    }
    LazyColumn(Modifier.fillMaxWidth(), state = list) {
        item(key = "activity") {
            val place = Modifier.padding(horizontal = 10.dp, vertical = 4.dp)
            Unfolding(tasks) { ChatTasks(it, place) }
            Unfolding(view.helpers.takeIf { it.isNotEmpty() }) { ChatHelpers(it, agent, place) }
        }
        items(waiting, key = { it.id }) { queued -> Queued(chat, queued, agent, showTerminal) }
    }
}

/** The question of the agent. Without one, that it reads an answer, or the key to go on with its task. */
@Composable
private fun DockQuestion(
    chat: SessionChat,
    view: ChatView,
    agent: AgentKind,
    goOn: (() -> Unit)?,
    showTerminal: () -> Unit
) {
    val fading = fade<Float>()
    val exitFade = if (reducedMotion()) snap<Float>() else tween(120)
    val rising = snappy<IntOffset>()
    val sizing = snappy<IntSize>()
    val drop = with(LocalDensity.current) { 8.dp.roundToPx() }
    AnimatedContent(
        view.reply,
        transitionSpec = {
            (fadeIn(fading) + slideInVertically(rising) { it / 3 }) togetherWith
                (fadeOut(exitFade) + slideOutVertically(rising) { drop }) using
                SizeTransform(clip = false) { _, _ -> sizing }
        },
        contentKey = { it?.ask?.id },
        label = "question"
    ) { shown ->
        if (shown != null) {
            Box(Modifier.padding(horizontal = 10.dp, vertical = 4.dp)) {
                ChatAskCard(chat, view, shown, agent, showTerminal)
            }
        } else if (view.replies.isNotEmpty()) {
            ProgressCaption(
                stringResource(R.string.chat_waiting_for, agentLabel(agent)),
                Modifier.padding(horizontal = 12.dp, vertical = 4.dp)
            )
        } else if (goOn != null && !view.working) {
            KodosiButton(
                stringResource(R.string.continue_task),
                onClick = goOn,
                modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                kind = ButtonKind.SECONDARY,
                size = ButtonSize.SMALL
            )
        }
    }
}

/** Files that the draft lost, and what did not work, each with a way out. */
@Composable
private fun DockProblems(chat: SessionChat, view: ChatView, attachments: DockAttachments) {
    val message = view.answering == null
    val missing = if (message) chat.draft.missingFiles else emptyList()
    if (missing.isNotEmpty()) {
        Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.Top) {
            Text(
                stringResource(R.string.chat_attach_again, missing.joinToString()),
                Modifier.weight(1f).heightIn(min = 48.dp).wrapContentHeight(),
                style = KodosiType.footnote,
                color = KodosiTheme.colors.inkMuted
            )
            NoticeKey(stringResource(R.string.remove), 48.dp, chat.draft::removeMissingFiles)
        }
    }
    val unconfirmed = if (view.reply?.state == ChatReply.State.UNCONFIRMED) {
        stringResource(if (view.linked) R.string.chat_answer_unconfirmed else R.string.reconnecting)
    } else {
        null
    }
    val problem = if (message) attachments.refusal ?: chat.draft.failure else null
    Unfolding(view.failure ?: unconfirmed ?: problem) { failure ->
        Row(Modifier.padding(horizontal = 16.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            StatusSign(SessionSign.FAILED, 11.dp)
            Spacer(Modifier.width(7.dp))
            Text(
                failure,
                Modifier.weight(1f),
                style = KodosiType.footnote,
                color = KodosiTheme.colors.inkMuted,
                maxLines = 3
            )
            if (view.canReopen) NoticeKey(stringResource(R.string.try_again), 44.dp, chat::reopen)
        }
    }
}

@Composable
private fun NoticeKey(words: String, height: Dp, act: () -> Unit) = Text(
    words,
    Modifier.heightIn(min = height).clickable(role = Role.Button, onClick = act)
        .padding(horizontal = 8.dp).wrapContentHeight(),
    style = KodosiType.footnote,
    color = KodosiTheme.colors.ink
)

/** What the words in the box begin to name: a command of the agent, or another agent. */
@Composable
private fun DockSuggestions(
    chat: SessionChat,
    view: ChatView,
    draft: TextFieldState,
    handOff: (ChatPeer) -> Boolean,
    choose: (ChatCommand) -> Unit
) {
    val commands by remember(draft, view.commands, view.answering) {
        derivedStateOf {
            if (view.answering == null && !chat.draft.literal) {
                ChatCommandMatch.commands(view.commands, draft.text)
            } else {
                emptyList()
            }
        }
    }
    var handedOff by remember { mutableStateOf<String?>(null) }
    val query by remember(draft, view.commands, view.answering) {
        derivedStateOf {
            val done = handedOff != null && handedOff == draft.text.toString()
            if (draft.selection.collapsed && commands.isEmpty() && !done) {
                ChatMentionMatch.query(draft.text, draft.selection.end)
            } else {
                null
            }
        }
    }
    val peers = query?.let { ChatMentionMatch.peers(view.peers, it) }.orEmpty()
    val place = Modifier.padding(start = 10.dp, end = 10.dp, top = 4.dp)
    Unfolding(commands.takeIf { it.isNotEmpty() }) { ChatCommandList(it, choose, place) }
    Unfolding(peers.takeIf { it.isNotEmpty() }) { named ->
        ChatPeerList(named, { ChatMentionMatch.complete(draft, it) }, place, handOff = { peer ->
            if (query != null && handOff(peer)) {
                ChatMentionMatch.complete(draft, null)
                handedOff = draft.text.toString()
            }
        })
    }
}

@Composable
private fun NoAgent() = Text(
    stringResource(R.string.chat_no_agent),
    style = KodosiType.footnote,
    color = KodosiTheme.colors.inkFaint,
    textAlign = TextAlign.Center,
    modifier = Modifier.fillMaxWidth().navigationBarsPadding().padding(vertical = 14.dp)
)

/** The box to write in, or the bar of a dictation. */
@Composable
private fun DockComposer(
    chat: SessionChat,
    view: ChatView,
    agent: AgentKind,
    draft: TextFieldState,
    talk: ChatTalk,
    startTalk: TalkStart,
    attachments: DockAttachments,
    compact: Boolean,
    send: () -> Unit,
    facts: @Composable () -> Unit
) {
    val keyboard = LocalSoftwareKeyboardController.current
    val hideKeyboard = rememberHideKeyboard()
    val field = remember { FocusRequester() }
    val typing = remember { MutableInteractionSource() }
    val focused by typing.collectIsFocusedAsState()
    val writes = view.answering == null && (talk.on || (focused && WindowInsets.isImeVisible))
    DisposableEffect(chat, writes) {
        chat.draft.writing = writes
        onDispose { chat.draft.writing = false }
    }
    val ask = view.answering?.ask
    val missing = if (ask == null) chat.draft.missingFiles else emptyList()
    val sending = chat.draft.sending
    Fading(talk.on, Modifier.navigationBarsPadding(), sizing = snappy<IntSize>()) { talking ->
        if (talking) {
            TalkBar(talk)
        } else {
            MessageComposer(
                draft,
                busy = sending,
                send = send.takeIf { view.canWrite },
                enabled = view.canCompose,
                focusRequester = field,
                placeholder = when (ask?.body) {
                    null -> stringResource(R.string.chat_message_agent, agentLabel(agent))
                    AskBody.Terminal -> ""
                    else -> stringResource(R.string.chat_say_instead)
                },
                stop = if (view.working) chat::stop else null,
                talkLabel = stringResource(R.string.chat_dictate),
                talk = {
                    hideKeyboard()
                    startTalk()
                }.takeIf { talk.recognizes && missing.isEmpty() },
                attachments = attachments.composer(
                    view.canWrite && view.canCompose && !sending,
                    sendable = attachments.attached.isNotEmpty() || attachments.preparing > 0,
                    ready = missing.isEmpty() && attachments.preparing == 0,
                    showPreview = !compact
                ).takeIf { ask == null },
                interaction = typing,
                facts = facts,
                answer = {
                    chat.turnToQuestion()
                    // A phone on its side has no room for the question while the keyboard is there.
                    chat.focusDraft = !compact
                    if (compact) hideKeyboard()
                }.takeIf { view.canTurnToQuestion }
            )
            // The field takes the focus once it can, as when the chat links again.
            if (chat.focusDraft && view.canCompose) {
                LaunchedEffect(Unit) {
                    field.requestFocus()
                    keyboard?.show()
                    chat.focusDraft = false
                }
            }
        }
    }
}
