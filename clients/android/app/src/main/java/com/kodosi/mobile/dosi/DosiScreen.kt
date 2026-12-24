package com.kodosi.mobile.dosi

import android.Manifest
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.account.AccountState
import com.kodosi.mobile.canvas.CanvasArrival
import com.kodosi.mobile.canvas.CanvasKey
import com.kodosi.mobile.canvas.screen.WindowControls
import com.kodosi.mobile.chat.ChatFind
import com.kodosi.mobile.chat.ChatMentionMatch
import com.kodosi.mobile.chat.ChatPeer
import com.kodosi.mobile.chat.ChatPeerList
import com.kodosi.mobile.chat.DockAttachments
import com.kodosi.mobile.chat.DraftActions
import com.kodosi.mobile.chat.rememberDockAttachments
import com.kodosi.mobile.chat.rememberThreadFind
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.talk.PermissionNote
import com.kodosi.mobile.talk.TalkNote
import com.kodosi.mobile.talk.TalkNoteLine
import com.kodosi.mobile.talk.TalkStart
import com.kodosi.mobile.talk.rememberTalkStart
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.DosiFace
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.Fading
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LatestKey
import com.kodosi.mobile.ui.MenuKey
import com.kodosi.mobile.ui.MessageComposer
import com.kodosi.mobile.ui.OfflineNote
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.compactWindow
import com.kodosi.mobile.ui.notificationSettingsIntent
import com.kodosi.mobile.ui.rememberEndFollowing
import com.kodosi.mobile.ui.rememberHideKeyboard
import com.kodosi.mobile.ui.rememberRuntimePermission
import com.kodosi.mobile.ui.snappy

@Composable
fun DosiScreen(
    model: AppModel,
    back: (() -> Unit)?,
    canvas: (RuntimeSession, String?) -> Unit,
    target: (DosiTarget) -> Unit
) {
    val state by model.dosi.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val computers = state.computers(account)
    val talk = model.dosiTalk
    val computer = talk.computer ?: state.computer(account)
    val shown = state.canvas(account, talk.computer)
    val draft = model.dosi.draft
    val attachments = rememberDockAttachments(draft.attachments, draft.scope)
    val field = remember { FocusRequester() }
    val typing = remember { MutableInteractionSource() }
    val composing by typing.collectIsFocusedAsState()
    LaunchedEffect(state.asked) {
        val asked = state.asked ?: return@LaunchedEffect
        draft.unsent.line(asked)
        model.dosi.asked()
        field.requestFocus()
    }
    val talking = talk.phase != DosiTalk.Phase.OFF
    val startTalk = rememberDosiTalk(model, state.talkComputer(account) != null, computer)
    val hideKeyboard = rememberHideKeyboard()
    val scroll = rememberLazyListState()
    val rows = remember(state.items, state.canvases, state.status.turn) { state.rows() }
    val end = rows.size + 1 + listOf(state.status.pending, state.status.workingOn != null).count { it }
    val following = rememberEndFollowing(scroll, end)
    var finding by rememberSaveable { mutableStateOf(false) }
    val before = if (state.earlier) 1 else 0
    val find = rememberThreadFind(rows, finding, scroll, following, model.dosi::writing, before) { index, row, needle ->
        row.findCandidates(index, needle, model.dosi)
    }
    val open = !talking && !draft.sending && computer != null && state.status.takesMessages
    val drafts = remember(draft) {
        DraftActions(draft.words) { words ->
            draft.words.edit {
                append(words)
                selection = TextRange(length)
            }
            field.requestFocus()
        }
    }.takeIf { open }
    Column(Modifier.fillMaxSize().imePadding()) {
        if (!compactIme()) DosiHeader(model, back, shown, canvas, written = rows.isNotEmpty()) { finding = true }
        ChatFind(find) {
            finding = false
            hideKeyboard()
        }
        Box(Modifier.weight(1f)) {
            shown?.let { session -> CanvasArrival(model.canvas, session) { canvas(session, it) } }
            DosiThread(model, state, rows, find, scroll, following, drafts, canvas, target) {
                if (computers.isEmpty()) {
                    EmptyState(
                        stringResource(R.string.no_computer),
                        stringResource(R.string.no_computer_message),
                        AppSymbol.DOSI
                    )
                } else if (computer == null) {
                    Text(stringResource(R.string.choose_computer), style = KodosiType.body)
                } else {
                    DosiWelcome(state.mood(listening = composing), model.dosi.canSubmit(account)) { ask ->
                        model.act { model.dosi.send(ask, computer) }
                    }
                }
            }
        }
        if (!finding && !compactIme()) {
            LatestKey({ following.behind }, Modifier.align(Alignment.CenterHorizontally)) {
                following.on = true
                scroll.animateScrollToItem(end)
            }
        }
        if (shown != null) WindowControls(model, shown, microphoneBusy = talking)
        val reachable = computer != null && account.isOnline(computer.device) &&
            (attachments.attached.isEmpty() || shown?.isConnected == true)
        Unfolding(computers.isNotEmpty() && (computers.size > 1 || !reachable)) {
            DosiComputers(computers, computer, reachable, enabled = !talking && !draft.sending, model.dosi::pick)
        }
        DosiConnection(model, account.online, state, Modifier.fillMaxWidth().padding(horizontal = 12.dp))
        Unfolding(attachments.refusal ?: draft.failure) { ErrorNote(it, Modifier.padding(horizontal = 12.dp)) }
        TalkNoteLine(talk.note, startTalk) { talk.note = null }
        TalkNotificationNote(model, talking)
        if (composing && open && !finding && state.status.questions == 0) DosiMentions(model, draft.words)
        Fading(talking, sizing = snappy<IntSize>()) { inTalk ->
            if (inTalk) {
                DosiTalkBar(
                    talk.shown.takeIf { talk.phase == DosiTalk.Phase.ON },
                    { talk.level },
                    state.mood(),
                    talk.usingSoniox,
                    talk::end
                )
            } else {
                DosiComposer(model, state, account, attachments, field, typing) {
                    hideKeyboard()
                    startTalk()
                }
            }
        }
    }
}

/** The key that starts a talk with [computer]. A talk that was wanted starts once the page shows, and ends with it. */
@Composable
private fun rememberDosiTalk(model: AppModel, reachable: Boolean, computer: DosiComputer?): TalkStart {
    val talk = model.dosiTalk
    val draft = model.dosi.draft
    val talking = talk.phase != DosiTalk.Phase.OFF
    val canTalk = talk.available && reachable
    var visible by remember { mutableStateOf(false) }
    LifecycleResumeEffect(Unit) {
        visible = true
        model.screen.dosi = true
        onPauseOrDispose {
            visible = false
            model.screen.dosi = false
        }
    }
    val start = key(draft, computer?.device) {
        rememberTalkStart({ talk.note = TalkNote.MICROPHONE }) {
            if (model.dosi.draft === draft && computer != null) model.startDosiTalk(computer.device)
        }
    }
    LaunchedEffect(talk.wanted, canTalk, visible) {
        if (talk.wanted && canTalk && visible) {
            talk.forgetWish()
            if (!talking) start()
        }
    }
    val screen = LocalView.current
    val activity = LocalActivity.current
    DisposableEffect(talk) {
        onDispose {
            val leaves = activity?.isChangingConfigurations != true && model.inFront && !model.lock.locked.value
            if (leaves) talk.end()
        }
    }
    DisposableEffect(talking) {
        screen.keepScreenOn = talking
        onDispose { screen.keepScreenOn = false }
    }
    return start
}

@Composable
private fun DosiHeader(
    model: AppModel,
    back: (() -> Unit)?,
    shown: RuntimeSession?,
    canvas: (RuntimeSession, String?) -> Unit,
    written: Boolean,
    find: () -> Unit
) {
    var renewing by remember { mutableStateOf(false) }
    PageHeader(stringResource(R.string.dosi), back, actions = {
        if (shown?.canvas?.isEmpty == false) {
            CanvasKey(model.canvas, shown.id) { canvas(shown, null) }
        }
        if (written) {
            ActionIcon(AppSymbol.COMPOSE, R.string.new_chat, { renewing = true })
            MenuKey(AppSymbol.MENU, R.string.more) {
                Item(stringResource(R.string.chat_find)) { find() }
            }
        }
    })
    if (renewing) {
        ConfirmDialog(
            stringResource(R.string.new_chat_title),
            stringResource(R.string.new_chat_message),
            stringResource(R.string.start_new_chat),
            { renewing = false },
            destructive = true
        ) { model.act { model.dosi.renew() } }
    }
}

/** Why Dosi does not answer now. */
@Composable
private fun DosiConnection(model: AppModel, online: Boolean, state: DosiState, modifier: Modifier) {
    val problem = state.snapshot?.syncProblem
    when {
        !online -> OfflineNote(model.account::retryConnection, modifier)

        problem != null -> Text(
            problem,
            modifier = modifier.semantics { liveRegion = LiveRegionMode.Polite },
            style = KodosiType.footnote,
            color = KodosiTheme.colors.inkMuted
        )

        state.status.state == DosiStatus.State.CONNECTING -> ProgressCaption(state.status.line, modifier)
    }
}

@Composable
private fun DosiComposer(
    model: AppModel,
    state: DosiState,
    account: AccountState,
    attachments: DockAttachments,
    field: FocusRequester,
    typing: MutableInteractionSource,
    talk: () -> Unit
) {
    val draft = model.dosi.draft
    val composing by typing.collectIsFocusedAsState()
    val hideKeyboard = rememberHideKeyboard()
    val compact = compactWindow()
    MessageComposer(
        draft.words,
        draft.sending,
        focusRequester = field,
        placeholder = stringResource(R.string.ask_dosi),
        stop = (model.dosi::stop).takeIf { state.status.busy },
        interaction = typing,
        leading = {
            Box(Modifier.size(44.dp), Alignment.Center) {
                DosiFace(state.mood(listening = composing), 24.dp)
            }
        },
        send = {
            if (!model.lock.locked.value && model.dosi.draft === draft) {
                model.dosi.submit(model.account.state.value)
                if (compact) hideKeyboard()
            }
        },
        attachments = attachments.composer(
            enabled = !draft.sending,
            sendable = attachments.attached.isNotEmpty(),
            ready = attachments.preparing == 0 && model.dosi.canSubmit(account)
        ),
        talk = talk.takeIf { model.dosiTalk.available && state.talkComputer(account) != null }
    )
}

/** Which computer answers. */
@Composable
private fun DosiComputers(
    computers: List<DosiComputer>,
    computer: DosiComputer?,
    reachable: Boolean,
    enabled: Boolean,
    pick: (String) -> Unit
) {
    var choosing by remember { mutableStateOf(false) }
    Box(Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
        KodosiButton(
            { choosing = true },
            kind = ButtonKind.SECONDARY,
            size = ButtonSize.SMALL,
            enabled = enabled
        ) {
            AppIcon(if (reachable || computer == null) AppSymbol.COMPUTER else AppSymbol.OFFLINE)
            Spacer(Modifier.width(6.dp))
            Text(
                when {
                    computer == null -> stringResource(R.string.choose_computer)
                    reachable -> computer.name
                    else -> "${computer.name} \u00b7 ${stringResource(R.string.not_connected)}"
                },
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false)
            )
            if (computers.size > 1 || computer == null) {
                Spacer(Modifier.width(6.dp))
                AppIcon(AppSymbol.CHEVRONS, tint = KodosiTheme.colors.inkFaint)
            }
        }
        KodosiMenu(choosing, { choosing = false }) {
            computers.forEach { option -> Item(option.name) { pick(option.device) } }
        }
    }
}

/** A talk that goes on in the background needs a notification to end it. */
@Composable
private fun TalkNotificationNote(model: AppModel, talking: Boolean) {
    val permission = rememberRuntimePermission(
        Manifest.permission.POST_NOTIFICATIONS,
        model.preferences,
        ::notificationSettingsIntent
    )
    var enabled by remember { mutableStateOf(model.notifications.notificationsEnabled) }
    var dismissed by remember(talking) { mutableStateOf(false) }
    LifecycleResumeEffect(Unit) {
        enabled = model.notifications.notificationsEnabled
        if (permission.granted && enabled) DosiTalkService.refresh()
        onPauseOrDispose {}
    }
    Unfolding(talking && !(permission.granted && enabled) && !dismissed) {
        val canAsk = !permission.granted && !permission.permanentlyDenied
        PermissionNote(R.string.dosi_talk_notifications_off, canAsk, { dismissed = true }) {
            if (permission.granted) {
                permission.openSettings()
            } else {
                model.preferences.notificationPermissionAsked()
                permission.request(opensSettings = true) { granted ->
                    enabled = model.notifications.notificationsEnabled
                    if (granted) {
                        DosiTalkService.refresh()
                        model.updatePush(force = true)
                    }
                }
            }
        }
    }
}

@Composable
private fun DosiMentions(model: AppModel, draft: TextFieldState) {
    if (!draft.selection.collapsed) return
    val query = ChatMentionMatch.query(draft.text, draft.selection.end) ?: return
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val peers = remember(catalog.sessions) { catalog.sessions.mapNotNull(RuntimeSession::dosiMention) }
    val matches = remember(peers, query) { ChatMentionMatch.peers(peers, query) }
    if (matches.isNotEmpty()) {
        ChatPeerList(
            matches,
            pick = { peer ->
                if (model.sessions.session(peer.terminal)?.dosiMention() == peer) ChatMentionMatch.complete(draft, peer)
            },
            modifier = Modifier.padding(horizontal = 10.dp)
        )
    }
}

internal fun RuntimeSession.dosiMention(): ChatPeer? {
    if (hidden || dosi || stopped || status != RuntimeSession.Status.RUNNING || !canOpen || !agent.isAgent) return null
    return ChatPeer(id, name, program.orEmpty(), hostName.orEmpty())
}
