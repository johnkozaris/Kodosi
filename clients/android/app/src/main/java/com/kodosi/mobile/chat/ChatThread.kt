package com.kodosi.mobile.chat

import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.absoluteOffset
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.text.selection.SelectionState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.round
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.StatusForm
import com.kodosi.mobile.sessions.agentLabel
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LatestKey
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.ProjectMark
import com.kodosi.mobile.ui.SelectableWords
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.copyText
import com.kodosi.mobile.ui.moving
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberEndFollowing
import com.kodosi.mobile.ui.spokenAction
import com.kodosi.mobile.ui.tint
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

@Composable
internal fun ChatThread(
    view: ChatView,
    agent: AgentKind,
    me: String?,
    sent: Int,
    terminals: MentionSessions,
    hideKeyboard: () -> Unit,
    openFile: (String) -> Unit,
    finding: Boolean,
    closeFind: () -> Unit,
    modifier: Modifier = Modifier
) {
    val chat = view.chat ?: return Spacer(modifier)
    val starting = remember(chat.queued) { chat.queued.firstOrNull { it.starting } }
    val now = chat.now != null
    val rows = remember(chat.items, chat.rows, starting, me, now) { chatRows(chat, me) }
    val list = rememberLazyListState(initialFirstVisibleItemIndex = rows.size)
    val following = rememberEndFollowing(list, rows.size)
    val query = rememberTextFieldState()
    val needle = if (finding) query.text.trim().toString() else ""
    val matches = rememberFindHits(rows, needle, LocalChatWritings.current) { index, row ->
        row.findCandidates(index, needle)
    }
    val search = if (finding) rememberChatFind(needle, matches) else null
    val matchHit = search?.hit
    val matchRow = matchHit?.entryIndex
    val passage = remember(matchHit, needle) { matchHit?.let { FindPassage(needle) } }
    val latestAnswerId = remember(rows) {
        rows.lastOrNull {
            (it is ChatRow.Foot && it.words != null) || (it is ChatRow.Item && it.words != null && it.end != null)
        }?.id
    }
    // The step or passage inside the row handles changes within that row.
    LaunchedEffect(matchRow) {
        if (matchRow != null) {
            following.on = false
            list.scrollToItem(matchRow)
        }
    }
    val end by rememberUpdatedState(rows.size)
    LaunchedEffect(sent) {
        if (sent == 0) return@LaunchedEffect
        following.on = true
        list.animateScrollToItem(end)
    }
    val window = LocalView.current
    val density = LocalDensity.current
    val keyboard = WindowInsets.ime
    val compact = compactIme()
    var top by remember { mutableFloatStateOf(0f) }
    val doing = if (now) ChatWords.now(view) else ""
    Column(modifier) {
        if (search != null) {
            ChatFind(query, search, close = closeFind)
        }
        Box(
            Modifier.weight(1f).fillMaxWidth().onGloballyPositioned { top = it.positionInRoot().y }.pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    do {
                        val change =
                            awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id }
                                ?: break
                        val raised = keyboard.getBottom(density)
                        val below = top + change.position.y >= window.height - raised
                        if (raised > 0 && below && change.position.y > change.previousPosition.y) {
                            hideKeyboard()
                            break
                        }
                    } while (change.pressed)
                }
            }
        ) {
            LazyColumn(Modifier.fillMaxSize().nestedScroll(following), state = list) {
                items(
                    rows,
                    key = { it.id },
                    contentType = { if (it is ChatRow.Item) it.body::class else it::class }
                ) { row ->
                    val hit = matchHit?.takeIf { rows[it.entryIndex].id == row.id }
                    val found = hit?.targetId == row.id
                    Box(Modifier.fillMaxWidth().padding(horizontal = 14.dp).matchMark(found).then(moving())) {
                        CompositionLocalProvider(LocalFindPassage provides passage.takeIf { found }) {
                            ThreadRow(row, doing, agent, terminals, row.id == latestAnswerId, hit, openFile) {
                                following.on = false
                            }
                        }
                    }
                }
                item(key = "tail") {
                    Spacer(Modifier.height(if (compact) 4.dp else 16.dp))
                }
            }
            if (rows.isEmpty() && view.state != ChatState.WORKING) {
                AgentMark(agent, 40.dp, Modifier.align(Alignment.Center))
            }
        }
        if (!finding && !compact) {
            LatestKey(following, list, end, Modifier.align(Alignment.CenterHorizontally))
        }
    }
}

@Composable
private fun ThreadRow(
    row: ChatRow,
    doing: String,
    agent: AgentKind,
    terminals: MentionSessions,
    latest: Boolean,
    findHit: ChatFindHit?,
    openFile: (String) -> Unit,
    hold: () -> Unit
) {
    val colors = KodosiTheme.colors
    when (row) {
        is ChatRow.Day -> DayCapsule(ChatWords.day(row.at), Modifier.fillMaxWidth().padding(top = 16.dp, bottom = 4.dp))

        is ChatRow.Person ->
            if (row.said.relay != null) Relayed(row, row.said.relay, terminals, hold) else Said(row, terminals, hold)

        is ChatRow.Head -> Row(Modifier.padding(top = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            AgentMark(agent, 18.dp)
            Spacer(Modifier.width(6.dp))
            Text(agentLabel(agent), style = KodosiType.subhead, color = colors.ink, maxLines = 1)
            Spacer(Modifier.width(6.dp))
            if (row.at > 0) {
                Text(ChatWords.time(row.at), style = KodosiType.caption, color = colors.inkFaint, maxLines = 1)
            }
        }

        is ChatRow.Work -> Box(Modifier.fillMaxWidth().padding(top = 6.dp)) {
            ChatWork(row.items, row.trail, findHit, hold)
        }

        is ChatRow.Item -> Box(Modifier.fillMaxWidth().padding(top = if (row.apart) 0.dp else 6.dp)) {
            AgentItem(row, latest, reveal = findHit?.targetId == row.id, openFile, hold)
        }

        is ChatRow.Foot -> Box(Modifier.fillMaxWidth().padding(top = 6.dp)) {
            TurnFoot(row.end, row.words.takeIf { latest })
        }

        ChatRow.Now -> WorkingLabel(doing, Modifier.padding(top = 8.dp, bottom = 4.dp))
    }
}

@Composable
private fun AgentItem(
    row: ChatRow.Item,
    latest: Boolean,
    reveal: Boolean,
    openFile: (String) -> Unit,
    hold: () -> Unit
) {
    val colors = KodosiTheme.colors
    when (val body = row.body) {
        is ChatBody.Reasoning ->
            Reasoning(row.id, body.text, true, hold, reveal = reveal, writing = LocalChatWritings.current(row.id))

        is ChatBody.CanvasFile -> CanvasResult(body.name, body.key in LocalProseShown.current) { openFile(body.key) }

        is ChatBody.Sources -> Sources(row.id, body.sources, hold, reveal)

        is ChatBody.Text, is ChatBody.Tool -> Column {
            val words = row.words.orEmpty()
            if (body is ChatBody.Tool) {
                Row(Modifier.padding(bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    AppIcon(AppSymbol.TASKS, Modifier.size(11.dp), tint = colors.inkFaint)
                    Spacer(Modifier.width(5.dp))
                    Text(stringResource(R.string.chat_mode_plan), style = KodosiType.caption, color = colors.inkFaint)
                }
            }
            MessageActions(words, hold, Modifier.fillMaxWidth(), row.live) {
                ChatProse(words, row.live, writing = if (row.live) LocalChatWritings.current(row.id) else null)
            }
            row.end?.let { TurnFoot(it, words.takeIf { latest }) }
        }

        is ChatBody.Pictures -> ShownPictures(body.pictures, body.text)

        is ChatBody.Note -> Note(body.note)

        is ChatBody.Person, is ChatBody.Turn -> Unit
    }
}

@Composable
private fun Note(note: ChatNote) {
    val colors = KodosiTheme.colors
    when (note) {
        ChatNote.Compacted ->
            DayCapsule(stringResource(R.string.chat_compacted), Modifier.fillMaxWidth().padding(vertical = 12.dp))

        ChatNote.Reverted -> Text(
            stringResource(R.string.chat_reverted),
            modifier = Modifier.fillMaxWidth().padding(vertical = 12.dp),
            style = KodosiType.caption,
            color = colors.inkMuted,
            textAlign = TextAlign.Center
        )

        is ChatNote.Failed -> Trouble(StatusForm.FAILED, note.error, ChatType.monoCaption) {
            if (note.text.isNotEmpty()) SelectableWords(note.text)
        }

        ChatNote.SignedOut -> Trouble(StatusForm.KEY, stringResource(R.string.sign_key), KodosiType.caption) {
            Text(stringResource(R.string.chat_signed_out_detail), style = KodosiType.caption, color = colors.inkMuted)
        }

        is ChatNote.Recap -> Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}) {
            AppIcon(AppSymbol.TEXT_APPEND, Modifier.padding(top = 3.dp).size(12.dp), tint = colors.inkFaint)
            Spacer(Modifier.width(8.dp))
            Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(
                    stringResource(R.string.chat_recap),
                    style = KodosiType.footnote,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.inkMuted
                )
                SelectionContainer { Text(note.text, style = KodosiType.footnote, color = colors.inkMuted) }
            }
        }
    }
}

@Composable
private fun Trouble(sign: StatusForm, title: String, style: TextStyle, detail: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            StatusSign(sign, 12.dp)
            Spacer(Modifier.width(6.dp))
            Text(title, style = style, color = KodosiTheme.colors.ink)
        }
        detail()
    }
}

@Composable
private fun TurnFoot(end: ChatEnd, words: String?) {
    val colors = KodosiTheme.colors
    Row(verticalAlignment = Alignment.CenterVertically) {
        if (words != null) MessageKeys(words)
        val tag = when (end.how) {
            TurnEnd.STOPPED -> R.string.chat_stopped
            TurnEnd.FAILED -> R.string.sign_failed
            TurnEnd.REFUSED -> R.string.chat_refused
            TurnEnd.DONE -> null
        }
        tag?.let {
            Capsule(stringResource(it))
            Spacer(Modifier.width(8.dp))
        }
        if (end.ms > 0) {
            Text(
                stringResource(R.string.chat_worked_for, ChatWords.duration(end.ms)),
                style = KodosiType.caption,
                color = colors.inkFaint
            )
        }
    }
}

private val FootHeight = 48.dp

private val FootKeyInset = (-4).dp

@Composable
internal fun MessageKeys(text: String) {
    val reads = MessageReader.reading == text
    if (compactIme() && !reads) return
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    Row(
        Modifier.height(FootHeight).offset(x = FootKeyInset),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        CopyKey(text, 30.dp)
        ActionIcon(
            if (reads) AppSymbol.STOP else AppSymbol.SPEAKER,
            if (reads) R.string.stop_reading else R.string.read_aloud,
            { if (reads) MessageReader.stop() else scope.launch { MessageReader.read(context, text) } },
            face = 30.dp,
            solid = reads
        )
    }
}

/** What a person wrote here, this one or someone else in the same conversation. */
@Composable
private fun Said(row: ChatRow.Person, terminals: MentionSessions, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    val fill = if (row.mine) colors.lifted else colors.raised
    val writer = row.said.by.takeIf { !row.mine && row.opens }
    Column(
        Modifier.fillMaxWidth().padding(start = 48.dp, top = if (row.opens) 16.dp else 4.dp),
        horizontalAlignment = Alignment.End,
        verticalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        if (writer != null) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                Text(stringResource(R.string.chat_sent_by), style = KodosiType.caption, color = colors.inkFaint)
                PersonAvatar(writer.name, writer.id, 15.dp)
                Text(
                    writer.name,
                    style = KodosiType.caption,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.inkMuted,
                    maxLines = 1
                )
            }
        }
        MessageActions(
            row.said.text,
            hold,
            Modifier.widthIn(max = 640.dp).raised(colors, MineShape, fill = fill)
        ) {
            Box(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) { PersonSaid(row.said, fill, terminals) }
        }
        if (row.closes && row.at > 0) {
            Text(ChatWords.time(row.at), style = KodosiType.caption, color = colors.inkFaint)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Relayed(row: ChatRow.Person, relay: ChatRelay, terminals: MentionSessions, hold: () -> Unit) {
    val colors = KodosiTheme.colors
    val isAgent = relay.agentLabel.isNotEmpty() || relay.agent.isNotEmpty()
    val kind = remember(relay.agent, relay.agentLabel) {
        AgentKind.of(relay.agent.ifEmpty { relay.agentLabel })
    }
    val peer = remember(relay.sessionId, relay.session, terminals) {
        terminals.resolve(relay.session, relay.sessionId)
    }
    val session = peer?.name ?: relay.session
    val stripeColor = when {
        isAgent -> kind.tint(null)
        relay.project.isNotEmpty() -> colors.accent
        else -> colors.hairline
    }
    Column(
        Modifier.fillMaxWidth().padding(start = 32.dp, top = 16.dp),
        horizontalAlignment = Alignment.End,
        verticalArrangement = Arrangement.spacedBy(5.dp)
    ) {
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.End),
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            if (isAgent) {
                RelayNote(
                    if (relay.person.isEmpty()) {
                        stringResource(R.string.chat_sent_by_your)
                    } else {
                        stringResource(R.string.chat_sent_by_possessive, relay.person)
                    }
                )
                RelayChip(
                    session.ifEmpty { relay.agentLabel.ifEmpty { agentLabel(kind) } },
                    open = peer?.let { { terminals.open(it.terminal) } }
                ) { AgentMark(kind, 13.dp) }
            } else if (relay.count <= 1) {
                RelayNote(stringResource(R.string.chat_sent_by))
                Row(
                    Modifier.heightIn(min = 24.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp)
                ) {
                    PersonAvatar(relay.person, relay.person, 15.dp)
                    Text(
                        relay.person,
                        style = KodosiType.caption,
                        fontWeight = FontWeight.SemiBold,
                        color = colors.ink,
                        maxLines = 1
                    )
                }
            } else {
                RelayNote(stringResource(R.string.chat_sent_by))
            }
            if (relay.project.isNotEmpty()) {
                RelayChip(relay.project, faint = true) { ProjectMark(relay.project, 13.dp) }
            }
            if (row.at > 0) RelayNote(ChatWords.time(row.at))
        }
        MessageActions(
            row.said.text,
            hold,
            Modifier.widthIn(max = 640.dp)
                .raised(colors, MineShape, fill = colors.raised)
                .drawBehind {
                    val barW = 3.dp.toPx()
                    val insetX = 4.dp.toPx()
                    val insetY = 8.dp.toPx()
                    drawRoundRect(
                        color = stripeColor,
                        topLeft = Offset(size.width - insetX - barW, insetY),
                        size = Size(barW, (size.height - insetY * 2).coerceAtLeast(0f)),
                        cornerRadius = CornerRadius(barW / 2f, barW / 2f)
                    )
                }
        ) {
            Column(
                Modifier.padding(start = 12.dp, end = 15.dp, top = 8.dp, bottom = 8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                if (relay.count > 1) {
                    Text(
                        pluralStringResource(R.plurals.chat_relay_batch, relay.count, relay.count, relay.project),
                        style = KodosiType.body,
                        fontWeight = FontWeight.Medium,
                        color = colors.ink
                    )
                    if (relay.person.isNotEmpty()) {
                        Text(relay.person, style = KodosiType.footnote, color = colors.inkMuted)
                    }
                } else {
                    PersonSaid(row.said, colors.raised, terminals)
                }
            }
        }
    }
}

@Composable
private fun RelayNote(text: String) {
    Box(Modifier.heightIn(min = 24.dp), contentAlignment = Alignment.Center) {
        Text(text, style = KodosiType.caption, color = KodosiTheme.colors.inkFaint)
    }
}

@Composable
private fun RelayChip(label: String, faint: Boolean = false, open: (() -> Unit)? = null, mark: @Composable () -> Unit) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(50)
    Row(
        Modifier.heightIn(min = 24.dp)
            .raised(colors, shape, fill = colors.raised)
            .clip(shape)
            .then(if (open != null) Modifier.clickable(role = Role.Button, onClick = open) else Modifier)
            .padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp)
    ) {
        mark()
        Text(
            label,
            style = KodosiType.caption,
            fontWeight = if (faint) null else FontWeight.SemiBold,
            color = if (faint) colors.inkMuted else colors.ink,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        if (open != null) AppIcon(AppSymbol.OPEN, Modifier.size(10.dp), tint = colors.inkFaint)
    }
}

@Composable
internal fun MessageActions(
    text: String,
    hold: () -> Unit,
    modifier: Modifier = Modifier,
    live: Boolean = false,
    content: @Composable () -> Unit
) {
    val context = LocalContext.current
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val holding by rememberUpdatedState(hold)
    val drafts = LocalDraftActions.current
    val reads = MessageReader.reading == text
    val copies = !live && text.isNotEmpty()
    var menu by remember { mutableStateOf(false) }
    var pressed by remember { mutableStateOf(IntOffset.Zero) }
    var selecting by remember { mutableStateOf(false) }
    val selection = remember { SelectionState() }
    val actions = buildList {
        add(MessageAction(stringResource(R.string.copy)) { context.copyText(text) })
        add(MessageAction(stringResource(R.string.select_text)) { selecting = true })
        if (drafts != null) {
            add(MessageAction(stringResource(R.string.chat_quote)) { drafts.quote(text) })
            add(MessageAction(stringResource(R.string.chat_use_draft), drafts.empty) { drafts.reuse(text) })
        }
        add(
            MessageAction(stringResource(if (reads) R.string.stop_reading else R.string.read_aloud)) {
                if (reads) MessageReader.stop() else scope.launch { MessageReader.read(context, text) }
            }
        )
    }
    LaunchedEffect(selecting) {
        if (!selecting) return@LaunchedEffect
        withFrameNanos {}
        selection.selectAll()
        snapshotFlow { selection.selectedTexts.isEmpty() }.first { it }
        selecting = false
    }
    val hears = Modifier.pointerInput(text) {
        detectTapGestures(onLongPress = {
            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
            holding()
            pressed = it.round()
            menu = true
        })
    }
    Box(
        modifier.semantics(mergeDescendants = true) {
            if (copies) customActions = actions.filter { it.enabled }.map { spokenAction(it.title, it.run) }
        }.then(if (copies && !selecting) hears else Modifier)
    ) {
        if (selecting) SelectionContainer(selection) { content() } else content()
        Box(Modifier.absoluteOffset { pressed }) {
            KodosiMenu(menu, { menu = false }) {
                actions.forEach { Item(it.title, enabled = it.enabled, choose = it.run) }
            }
        }
    }
}

private class MessageAction(val title: String, val enabled: Boolean = true, val run: () -> Unit)

internal val MineShape = RoundedCornerShape(topStart = 14.dp, topEnd = 14.dp, bottomStart = 14.dp, bottomEnd = 4.dp)
