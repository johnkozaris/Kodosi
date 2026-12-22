package com.kodosi.mobile.chat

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
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.AgentModels
import com.kodosi.mobile.sessions.StatusForm
import com.kodosi.mobile.sessions.agentLabel
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.MessageComposer
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.reducedMotion
import com.kodosi.mobile.ui.snappy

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
    val colors = KodosiTheme.colors
    val tasks = view.tasks.takeIf { list -> list.any { it.state != TaskState.DONE } }.orEmpty()
    val leaving = remember { mutableStateOf(tasks) }
    SideEffect { if (tasks.isNotEmpty()) leaving.value = tasks }
    val helpers = view.helpers
    val leavingHelpers = remember { mutableStateOf(helpers) }
    SideEffect { if (helpers.isNotEmpty()) leavingHelpers.value = helpers }
    var modelOpen by remember { mutableStateOf(false) }
    var usageOpen by remember { mutableStateOf(false) }
    var settingsOpen by remember { mutableStateOf(false) }
    val offersSettings = view.commands.any { it.opens == ChatControl.SETTINGS }
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    fun canOpen(control: ChatControl): Boolean {
        if (!view.canWriteMessage || chat.literalDraft ||
            chat.attachments.items.isNotEmpty() ||
            chat.attachments.preparing > 0 || chat.missingFiles.isNotEmpty()
        ) {
            return false
        }
        return when (control) {
            ChatControl.MODEL -> changesAgent && view.facts.model != null
            ChatControl.USAGE -> view.facts.hasUsage
            ChatControl.SETTINGS -> offersSettings
        }
    }
    val open: (ChatControl) -> Unit = { control ->
        focus.clearFocus()
        keyboard?.hide()
        when (control) {
            ChatControl.MODEL -> modelOpen = changesAgent
            ChatControl.USAGE -> usageOpen = true
            ChatControl.SETTINGS -> settingsOpen = offersSettings
        }
    }
    val choose: (ChatCommand) -> Unit = choose@{ command ->
        if (!view.canWriteMessage || chat.literalDraft || command !in view.commands) return@choose
        val control = command.opens
        if (control != null && canOpen(control)) {
            draft.clearText()
            open(control)
        } else {
            draft.setTextAndPlaceCursorAtEnd("/${command.name} ")
        }
    }
    val suggestions by remember(draft, view.commands, view.question) {
        derivedStateOf {
            if (view.question == null && !chat.literalDraft) {
                ChatCommandMatch.commands(view.commands, draft.text)
            } else {
                emptyList()
            }
        }
    }
    val shownSuggestions = remember { mutableStateOf(suggestions) }
    SideEffect { if (suggestions.isNotEmpty()) shownSuggestions.value = suggestions }
    var handedOff by remember { mutableStateOf<String?>(null) }
    val query by remember(draft, view.commands, view.question) {
        derivedStateOf {
            val text = draft.text
            val caret = draft.selection.end
            val sameAsHandedOff = handedOff != null && handedOff == text.toString()
            if (draft.selection.collapsed && suggestions.isEmpty() && !sameAsHandedOff) {
                ChatMentionMatch.query(text, caret)
            } else {
                null
            }
        }
    }
    val namedPeers = query?.let { ChatMentionMatch.peers(view.peers, it) }.orEmpty()
    val shownPeers = remember { mutableStateOf(namedPeers) }
    SideEffect { if (namedPeers.isNotEmpty()) shownPeers.value = namedPeers }
    val mentionPeer: (ChatPeer) -> Unit = { peer ->
        ChatMentionMatch.complete(draft, peer)
    }
    val handOffPeer: (ChatPeer) -> Unit = { peer ->
        if (query != null && handOff(peer)) {
            ChatMentionMatch.complete(draft, null)
            handedOff = draft.text.toString()
        }
    }
    val composer = remember { FocusRequester() }
    val type = { chat.focusDraft = true }
    LaunchedEffect(chat.focusDraft, talk) {
        if (chat.focusDraft) talk.end()
    }
    val sending by chat.sending.collectAsStateWithLifecycle()
    val startTalk = key(talk) {
        rememberTalkStart({ talk.permitted }, { talk.note = TalkNote.MICROPHONE }) {
            if (view.canCompose && !sending) talk.start()
        }
    }
    val attachments = rememberDockAttachments(chat.attachments, chat.scope)
    val ask = view.question
    val message = ask == null
    val refused = stringResource(R.string.did_not_work)
    val sendDraft = send@{
        if (talk.on || view.target != chat.view.value.target) return@send
        val control = view.control(draft.text.toString())
        if (control != null && canOpen(control)) {
            draft.clearText()
            open(control)
        } else {
            val sent = send()
            if (message) attachments.refusal = if (sent) null else refused
        }
    }
    val attachedSend = attachments.attached.isNotEmpty() || attachments.preparing > 0
    val unsent by chat.unsent.collectAsStateWithLifecycle()
    val missing = if (message) chat.missingFiles else emptyList()
    val ready = missing.isEmpty() && attachments.preparing == 0
    val away = view.linked && view.state == ChatState.AWAY
    val compact = compactIme()
    val fading = fade<Float>()
    val exitFade = if (reducedMotion()) snap<Float>() else tween(120)
    val rising = snappy<IntOffset>()
    val sizing = snappy<IntSize>()
    val drop = with(LocalDensity.current) { 8.dp.roundToPx() }
    DockLayout(
        asking = ask != null,
        above = {
            key(chat) {
                val waiting = view.queued.filterNot { it.starting }
                val list = rememberLazyListState(initialFirstVisibleItemIndex = waiting.size)
                val following = !list.canScrollForward && !list.isScrollInProgress
                LaunchedEffect(waiting.lastOrNull()?.id) {
                    if (following && waiting.isNotEmpty()) list.requestScrollToItem(waiting.size)
                }
                LazyColumn(Modifier.fillMaxWidth(), state = list) {
                    item(key = "activity") {
                        Unfolding(tasks.isNotEmpty()) {
                            ChatTasks(
                                tasks.ifEmpty { leaving.value },
                                Modifier.padding(horizontal = 10.dp, vertical = 4.dp)
                            )
                        }
                        Unfolding(helpers.isNotEmpty()) {
                            ChatHelpers(
                                helpers.ifEmpty { leavingHelpers.value },
                                agent,
                                Modifier.padding(horizontal = 10.dp, vertical = 4.dp)
                            )
                        }
                    }
                    items(waiting, key = { it.id }) { queued -> Queued(chat, queued, agent, showTerminal) }
                }
            }
        },
        card = {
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
        },
        notices = {
            if (missing.isNotEmpty()) {
                Row(
                    Modifier.padding(horizontal = 16.dp),
                    verticalAlignment = Alignment.Top
                ) {
                    Text(
                        stringResource(R.string.chat_attach_again, missing.joinToString()),
                        Modifier.weight(1f).heightIn(min = 48.dp).wrapContentHeight(),
                        style = KodosiType.footnote,
                        color = colors.inkMuted
                    )
                    Text(
                        stringResource(R.string.remove),
                        Modifier.heightIn(min = 48.dp).clickable(role = Role.Button, onClick = chat::removeMissingFiles)
                            .padding(horizontal = 8.dp).wrapContentHeight(),
                        style = KodosiType.footnote,
                        color = colors.ink
                    )
                }
            }
            val unconfirmed = if (view.reply?.state == ChatReply.State.UNCONFIRMED) {
                stringResource(if (view.linked) R.string.chat_answer_unconfirmed else R.string.reconnecting)
            } else {
                null
            }
            val problem = if (message) attachments.refusal ?: unsent else null
            Unfolding(view.failure ?: unconfirmed ?: problem) { failure ->
                Row(
                    Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    StatusSign(StatusForm.FAILED, 11.dp)
                    Spacer(Modifier.width(7.dp))
                    Text(
                        failure,
                        Modifier.weight(1f),
                        style = KodosiType.footnote,
                        color = colors.inkMuted,
                        maxLines = 3
                    )
                    if (view.canReopen) {
                        Text(
                            stringResource(R.string.try_again),
                            Modifier.heightIn(min = 44.dp).clickable(role = Role.Button, onClick = chat::reopen)
                                .padding(horizontal = 8.dp).wrapContentHeight(),
                            style = KodosiType.footnote,
                            color = colors.ink
                        )
                    }
                }
            }
            if (!away) {
                Unfolding(suggestions.isNotEmpty()) {
                    ChatCommandList(
                        suggestions.ifEmpty { shownSuggestions.value },
                        choose,
                        Modifier.padding(start = 10.dp, end = 10.dp, top = 4.dp)
                    )
                }
                Unfolding(namedPeers.isNotEmpty()) {
                    ChatPeerList(
                        namedPeers.ifEmpty { shownPeers.value },
                        mentionPeer,
                        Modifier.padding(start = 10.dp, end = 10.dp, top = 4.dp),
                        handOff = handOffPeer
                    )
                }
                TalkNoteLine(talk.note, startTalk) { talk.note = null }
                TalkBubble(talk, if (talk.on) draft.text.toString() else "", type)
                if (message && compact && !talk.on) attachments.Preview()
            }
        },
        below = {
            if (away) {
                Text(
                    stringResource(R.string.chat_no_agent),
                    style = KodosiType.footnote,
                    color = colors.inkFaint,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.fillMaxWidth().navigationBarsPadding().padding(vertical = 14.dp)
                )
            } else {
                AnimatedContent(
                    talk.on,
                    Modifier.navigationBarsPadding(),
                    transitionSpec = {
                        fadeIn(fading) togetherWith fadeOut(fading) using SizeTransform(clip = false) { _, _ -> sizing }
                    },
                    label = "talk bar"
                ) { talking ->
                    if (talking) {
                        TalkBar(talk)
                    } else {
                        MessageComposer(
                            draft,
                            busy = sending,
                            send = sendDraft,
                            enabled = view.canCompose,
                            focusRequester = composer,
                            placeholder = if (ask?.body == AskBody.Terminal) {
                                ""
                            } else if (ask != null) {
                                stringResource(R.string.chat_say_instead)
                            } else {
                                stringResource(R.string.chat_message_agent, agentLabel(agent))
                            },
                            stop = if (view.working) chat::stop else null,
                            talkLabel = stringResource(R.string.chat_dictate),
                            talk = {
                                focus.clearFocus()
                                keyboard?.hide()
                                startTalk()
                            }.takeIf { talk.recognizes && missing.isEmpty() },
                            attachments = attachments.composer(
                                view.canCompose && !sending,
                                attachedSend,
                                ready,
                                showPreview = !compact
                            ).takeIf { message },
                            facts = {
                                ChatFactKeys(
                                    view.facts,
                                    models,
                                    changesAgent,
                                    FactsMenus(modelOpen, { modelOpen = it }, usageOpen, { usageOpen = it }, agentMenu),
                                    if (offersSettings) ({ settingsOpen = true }) else null
                                )
                            }
                        )
                        // The field takes the focus once it can, as when the chat links again.
                        if (chat.focusDraft && view.canCompose) {
                            LaunchedEffect(Unit) {
                                composer.requestFocus()
                                keyboard?.show()
                                chat.focusDraft = false
                            }
                        }
                    }
                }
                if (settingsOpen) ChatSettingsSheet(chat, view.settings) { settingsOpen = false }
            }
        }
    )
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
private val CardKeeps = 140.dp

@Composable
private fun Queued(chat: SessionChat, queued: ChatQueued, agent: AgentKind, showTerminal: () -> Unit) {
    val colors = KodosiTheme.colors
    Column(
        Modifier.fillMaxWidth().padding(start = 48.dp, end = 14.dp),
        horizontalAlignment = Alignment.End
    ) {
        Row(Modifier.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
            if (queued.given == null) {
                ActionIcon(AppSymbol.CLOSE, R.string.remove, { chat.unqueue(queued) }, face = 24.dp)
            }
            MessageActions(
                queued.text,
                hold = {},
                Modifier.weight(1f, fill = false).widthIn(max = 640.dp).raised(colors, MineShape, fill = colors.lifted)
            ) {
                Box(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            QueuedSign(queued, agent)
                            val handoff = queued.handoff
                            if (handoff != null || queued.text.isNotEmpty()) {
                                Text(
                                    handoff?.let { handOffWords(it.name) } ?: AnnotatedString(queued.text),
                                    style = KodosiType.footnote,
                                    color = colors.ink,
                                    maxLines = 3,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.weight(1f, fill = false)
                                )
                            }
                            if (queued.pictures.isNotEmpty()) QueuedPictures(queued.pictures, colors.lifted)
                        }
                        if (queued.files.isNotEmpty()) FileTiles(queued.files, colors.lifted)
                    }
                }
            }
        }
        if (!queued.terminal && queued.refused != null) {
            Text(
                queued.refused,
                style = KodosiType.caption,
                color = colors.caution,
                textAlign = TextAlign.End,
                modifier = Modifier.widthIn(max = 640.dp).padding(bottom = 4.dp).clearAndSetSemantics {}
            )
        }
        if (queued.terminal) {
            NeedsTerminalView(
                Modifier.heightIn(min = 32.dp).clickable(role = Role.Button, onClick = showTerminal).wrapContentHeight()
            )
        }
    }
}

@Composable
private fun QueuedSign(queued: ChatQueued, agent: AgentKind) {
    val colors = KodosiTheme.colors
    val refusal = queued.refused
    when {
        queued.terminal -> AppIcon(
            AppSymbol.TERMINAL,
            Modifier.size(12.dp),
            description = stringResource(R.string.chat_needs_terminal_view),
            tint = colors.inkFaint
        )

        refusal != null -> StatusSign(
            StatusForm.FAILED,
            9.dp,
            Modifier.clearAndSetSemantics { contentDescription = refusal }
        )

        else -> AppIcon(
            AppSymbol.CLOCK,
            Modifier.size(12.dp),
            description = when (queued.given) {
                ChatGiven.STEP -> stringResource(R.string.chat_reads_before_next_step, agentLabel(agent))
                ChatGiven.TURN -> stringResource(R.string.chat_reads_after_turn, agentLabel(agent))
                null -> stringResource(R.string.chat_waiting_for, agentLabel(agent))
            },
            tint = colors.inkFaint
        )
    }
}
