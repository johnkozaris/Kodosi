package com.kodosi.mobile.share

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheetProperties
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.DraftRow
import com.kodosi.mobile.dosi.computer
import com.kodosi.mobile.dosi.computers
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionFace
import com.kodosi.mobile.sessions.TerminalConnection
import com.kodosi.mobile.sessions.agentLabel
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiSheet
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.raised
import kotlinx.coroutines.launch

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ShareSheet(model: AppModel, share: IncomingShare, visible: String?, open: (String?) -> Unit) {
    val colors = KodosiTheme.colors
    val account by model.account.state.collectAsStateWithLifecycle()
    val dosi by model.dosi.state.collectAsStateWithLifecycle()
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    var chosen by remember(share) { mutableStateOf<ShareDestination?>(null) }
    val preferred = (share.directDestination as? ShareDestination.Session)?.id
    val sessions = remember(catalog.sessions, preferred) {
        catalog.sessions.filter { it.shareable }.sortedByDescending { it.id == preferred }
    }
    val computers = dosi.computers(account)
    val close = { if (!share.sending) model.dismissShare(share) }
    val scope = rememberCoroutineScope()
    val files = share.attachments.items

    KodosiSheet(
        onDismissRequest = close,
        sheetState = rememberBottomSheetState(
            initialValue = SheetValue.Hidden,
            enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded)
        ),
        sheetGesturesEnabled = !share.sending,
        properties = ModalBottomSheetProperties(
            shouldDismissOnBackPress = !share.sending,
            shouldDismissOnClickOutside = !share.sending
        )
    ) {
        val focus = LocalFocusManager.current
        fun choose(target: ShareDestination?) {
            focus.clearFocus()
            share.failure = null
            chosen = target
            when (target) {
                is ShareDestination.Session -> open(target.id)

                is ShareDestination.Dosi -> {
                    target.device?.let { model.dosi.pick(it) }
                    open(null)
                }

                null -> Unit
            }
        }

        LazyColumn(
            Modifier.fillMaxWidth().imePadding().navigationBarsPadding().padding(horizontal = 16.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            item {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    if (chosen != null) {
                        ActionIcon(AppSymbol.BACK, R.string.back, { choose(null) }, enabled = !share.sending)
                    }
                    Text(
                        stringResource(R.string.share_action),
                        Modifier.weight(1f),
                        color = colors.ink,
                        style = KodosiType.title
                    )
                    if (files.isNotEmpty()) {
                        Text(
                            pluralStringResource(R.plurals.share_items_count, files.size, files.size),
                            style = KodosiType.footnote,
                            color = colors.inkMuted
                        )
                    }
                    ActionIcon(AppSymbol.CLOSE, R.string.close, close, enabled = !share.sending)
                }
            }
            if (files.isNotEmpty()) {
                item { DraftRow(files, 0) { scope.launch { share.attachments.remove(it) } } }
            }
            item("message") {
                KodosiField(
                    state = share.words,
                    modifier = Modifier.fillMaxWidth(),
                    placeholder = stringResource(R.string.share_add_message),
                    enabled = !share.sending,
                    lineLimits = TextFieldLineLimits.MultiLine(1, 3),
                    compact = true
                )
            }
            share.failure?.let { item { ErrorNote(it) } }
            if (share.sending) {
                item { KodosiSpinner(Modifier.size(20.dp)) }
                return@LazyColumn
            }
            val target = chosen
            if (target == null) {
                items(computers, key = { "dosi:${it.device}" }) { computer ->
                    val away = computer.device !in account.onlineHosts
                    TargetRow(
                        stringResource(R.string.dosi),
                        if (away) stringResource(R.string.host_offline, computer.name) else computer.name,
                        model.canChooseDosi(computer),
                        { choose(ShareDestination.Dosi(computer.device)) }
                    ) {
                        AppIcon(AppSymbol.DOSI, Modifier.size(22.dp), tint = colors.accentStrong)
                    }
                }
                items(sessions, key = { it.id }) { session ->
                    TargetRow(session.name, subtitle(session), true, {
                        choose(ShareDestination.Session(session.id, session.incarnationId))
                    }) {
                        AgentMark(session.agent, 22.dp, account = session.programAccount)
                    }
                }
                if (computers.isEmpty() && sessions.isEmpty()) {
                    item { Text(stringResource(if (catalog.loaded) R.string.no_computer else R.string.connecting)) }
                }
            } else if (target is ShareDestination.Dosi) {
                val computer = dosi.computer(account)?.takeIf { it.device == target.device }
                val hasFiles = files.isNotEmpty()
                if (computer != null) {
                    item { Text("${stringResource(R.string.dosi)} · ${computer.name}", color = colors.ink) }
                }
                item {
                    when {
                        !account.online || (hasFiles && target.device !in account.onlineHosts) -> Note(R.string.offline)

                        dosi.questions.isNotEmpty() -> Note(R.string.share_answer_first)

                        computer == null || !model.canChooseDosi(computer) -> Note(R.string.share_not_ready)

                        !model.dosi.canSubmit(account, hasFiles) -> Note(R.string.share_not_ready)

                        else -> Submit(
                            model,
                            share,
                            ShareAction.Dosi(computer, dosi.snapshot?.conversation?.string("id"))
                        )
                    }
                }
            } else if (target is ShareDestination.Session) {
                val session = sessions.firstOrNull { it.id == target.id && it.incarnationId == target.incarnation }
                if (session != null) item { Text("${session.name} · ${subtitle(session)}", color = colors.ink) }
                item {
                    when {
                        !account.online -> Note(R.string.offline)
                        session == null -> Note(R.string.share_session_unavailable)
                        session.programStatus?.kind != null -> Note(R.string.share_answer_first)
                        visible != session.id || !session.readyForShare() -> Note(R.string.share_not_ready)
                        else -> SessionAction(model, share, session)
                    }
                }
            }
        }
    }
}

@Composable
private fun SessionAction(model: AppModel, share: IncomingShare, session: RuntimeSession) {
    if (session.shownFace == SessionFace.TERMINAL) {
        val terminal = model.visibleTerminal
        if (terminal?.sessionId != session.id ||
            terminal.state.collectAsStateWithLifecycle().value != TerminalConnection.State.Rendered ||
            terminal.showsKeptScreen.collectAsStateWithLifecycle().value ||
            terminal.interrupted.collectAsStateWithLifecycle().value != null
        ) {
            Note(R.string.share_not_ready)
            return
        }
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Note(R.string.terminal_paste_note)
            Submit(model, share, ShareAction.Session(session, null))
        }
        return
    }
    val chat = model.canvas.chat(session.id)
    val view by chat.view.collectAsStateWithLifecycle()
    val busy by chat.sending.collectAsStateWithLifecycle()
    val destination = view.messageDestination
    when {
        view.question != null -> Note(R.string.share_answer_first)
        destination == null || busy || session.face == null -> Note(R.string.share_not_ready)
        else -> Submit(model, share, ShareAction.Session(session, destination))
    }
}

@Composable
private fun Note(message: Int) {
    Text(stringResource(message), color = KodosiTheme.colors.inkMuted, style = KodosiType.footnote)
}

@Composable
private fun Submit(model: AppModel, share: IncomingShare, action: ShareAction) {
    val paste = action is ShareAction.Session && action.chat == null
    val label = stringResource(if (paste) R.string.paste else R.string.send)
    var confirming by remember { mutableStateOf<ShareAction?>(null) }
    KodosiButton(
        label,
        { if (share.unconfirmed) confirming = action else model.sendShare(share, action) },
        Modifier.fillMaxWidth(),
        enabled = share.words.text.isNotBlank() || share.attachments.items.isNotEmpty()
    )
    confirming?.let { requested ->
        ConfirmDialog(
            title = stringResource(R.string.control_uncertain),
            message = model.words.outcomeUnknown,
            action = label,
            dismiss = { confirming = null },
            confirm = {
                confirming = null
                model.sendShare(share, requested)
            }
        )
    }
}

@Composable
private fun subtitle(session: RuntimeSession) = listOfNotNull(
    session.hostName,
    if (session.agent.isAgent) agentLabel(session.agent) else null,
    session.folderName?.takeUnless { it == session.name },
    when {
        !session.isOwner && session.ownerName != null -> stringResource(R.string.shared_by, session.ownerName)
        session.sharedWith.isNotEmpty() || session.projectId != null -> stringResource(R.string.shared)
        else -> null
    }
).joinToString(" · ")

@Composable
private fun TargetRow(
    title: String,
    subtitle: String,
    enabled: Boolean,
    choose: () -> Unit,
    leading: @Composable () -> Unit
) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(Radius.md)
    Row(
        Modifier.fillMaxWidth().raised(colors, shape, fill = colors.lifted).clip(shape)
            .clickable(enabled = enabled, onClick = choose).padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        leading()
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = KodosiType.body, color = colors.ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                subtitle,
                style = KodosiType.footnote,
                color = colors.inkMuted,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis
            )
        }
        AppIcon(AppSymbol.ARROW_RIGHT, Modifier.size(18.dp), tint = colors.inkMuted)
    }
}
