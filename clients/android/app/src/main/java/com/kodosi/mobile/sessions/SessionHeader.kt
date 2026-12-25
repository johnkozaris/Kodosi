package com.kodosi.mobile.sessions

import androidx.compose.animation.Crossfade
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.account.ComputerPower
import com.kodosi.mobile.terminal.TerminalView
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.HelperMarks
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LocalScreenRefresh
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.MenuKey
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.Popping
import com.kodosi.mobile.ui.SegmentOption
import com.kodosi.mobile.ui.SegmentedPill
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.computerSymbol
import com.kodosi.mobile.ui.fade

@Composable
internal fun SessionActions(
    model: AppModel,
    session: RuntimeSession,
    view: TerminalView?,
    back: () -> Unit,
    canvas: (String?) -> Unit,
    rename: () -> Unit,
    share: () -> Unit,
    close: () -> Unit,
    leave: () -> Unit,
    find: (() -> Unit)? = null
) {
    MenuKey(AppSymbol.MENU, R.string.session_actions) {
        find?.let { Item(stringResource(R.string.chat_find), choose = it) }
        if (session.canControl || session.canvas?.browser != null) {
            Item(stringResource(R.string.wake_browser)) { canvas("browser") }
        }
        Item(stringResource(if (session.isOwner) R.string.share_menu else R.string.sharing), choose = share)
        if (session.isOwner) Item(stringResource(R.string.rename), choose = rename)
        Item(stringResource(R.string.interrupt), enabled = session.canControl) {
            model.act { model.sessions.act("session.interrupt", session) }
        }
        Item(stringResource(R.string.close_session), enabled = session.canClose, choose = close)
        if (session.isOwner && session.hostOffline) {
            Item(stringResource(R.string.hide_session)) {
                model.act {
                    model.sessions.act("session.hide", session)
                    back()
                }
            }
        }
        if (session.canLeave) Item(stringResource(R.string.leave_session), choose = leave)
        LocalScreenRefresh.current?.let { Item(stringResource(R.string.refresh_screen), choose = it) }
        if (view != null) {
            Item(
                stringResource(R.string.paste),
                enabled = session.canControl && view.canPaste,
                choose = view::pasteClipboard
            )
            Item(stringResource(R.string.select_text), choose = view.selection::all)
        }
    }
}

@Composable
private fun <T : Any> NameSign(value: T?, content: @Composable (T) -> Unit) = Popping(value, key = { it != null }) {
    if (it != null) Row(Modifier.padding(start = 6.dp)) { content(it) }
}

private sealed interface HeaderLine {
    data class Notice(val words: String) : HeaderLine

    /** A session on its computer, and there in a folder or on a machine that its shell reached from there. */
    data class Place(
        val host: String,
        val system: ComputerPower.System?,
        val symbol: AppSymbol,
        val name: String?
    ) : HeaderLine
}

private val ShellContext.Place.symbol: AppSymbol
    get() = if (kind == ShellContext.Kind.REMOTE) AppSymbol.SERVER else AppSymbol.CONTAINER

@Composable
internal fun SessionHeader(
    session: RuntimeSession,
    retryConnection: () -> Unit,
    back: () -> Unit,
    rename: () -> Unit,
    showChanges: () -> Unit,
    system: ComputerPower.System?
) {
    val colors = KodosiTheme.colors
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.fillMaxWidth().padding(end = 4.dp)
    ) {
        ActionIcon(AppSymbol.BACK, R.string.back, back)
        AgentMark(
            session,
            24.dp,
            activity = if (session.isWorking) MarkActivity.WORKING else MarkActivity.AWAKE
        )
        Spacer(Modifier.width(8.dp))
        Column(
            Modifier.weight(1f).heightIn(min = 48.dp).clickable(
                null,
                null,
                enabled = session.isOwner,
                role = Role.Button,
                onClickLabel = stringResource(R.string.rename),
                onClick = rename
            ),
            verticalArrangement = Arrangement.Center
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Crossfade(session.name, Modifier.weight(1f, fill = false), fade(), label = "name") { name ->
                    OneLine(name, KodosiType.headline, colors.ink)
                }
                NameSign(session.helpers.takeIf { it > 0 }) { count ->
                    HelperMarks(session.agent, count, account = session.programAccount)
                }
                NameSign(session.sign) { sign -> StatusSign(sign, 13.dp) }
            }
            val host = session.hostLabel
            val place = session.context?.place
            val line = session.notice?.let { HeaderLine.Notice(it) } ?: HeaderLine.Place(
                if (session.direct) "$host · ${stringResource(R.string.straight_connection)}" else host,
                system,
                place?.symbol ?: AppSymbol.FOLDER,
                place?.name ?: session.folderName
            )
            Crossfade(line, animationSpec = fade(), label = "line") { shown ->
                when (shown) {
                    is HeaderLine.Notice -> OneLine(shown.words, KodosiType.footnote, colors.caution)

                    is HeaderLine.Place -> SpacedRow(4.dp) {
                        AppIcon(computerSymbol(shown.system), Modifier.size(10.dp), tint = colors.inkFaint)
                        OneLine(shown.host, KodosiType.caption, colors.inkFaint, Modifier.weight(1f, fill = false))
                        shown.name?.let {
                            AppIcon(AppSymbol.FORWARD, Modifier.size(7.dp), tint = colors.inkFaint)
                            AppIcon(shown.symbol, Modifier.size(10.dp))
                            OneLine(
                                it,
                                KodosiType.caption,
                                colors.inkMuted,
                                Modifier.weight(1f, fill = false),
                                cut = TextOverflow.MiddleEllipsis
                            )
                        }
                    }
                }
            }
        }
        session.changes?.let { changes -> BranchChangesKey(changes, showChanges) }
        if (session.isConnected && session.unreachable) {
            KodosiButton(stringResource(R.string.try_again), onClick = retryConnection, kind = ButtonKind.GHOST)
        }
    }
}

@Composable
internal fun FaceSwitch(chatting: Boolean, choose: (Boolean) -> Unit) {
    SegmentedPill(
        listOf(
            SegmentOption(stringResource(R.string.terminal), AppSymbol.TERMINAL),
            SegmentOption(stringResource(R.string.chat), AppSymbol.CHAT)
        ),
        if (chatting) 1 else 0,
        symbolic = true
    ) { choose(it == 1) }
}

@Composable
private fun BranchChangesKey(changes: BranchChanges, show: () -> Unit) {
    val description = stringResource(R.string.branch_changes, changes.added, changes.removed)
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .defaultMinSize(minHeight = 48.dp)
            .clickable(role = Role.Button, onClickLabel = stringResource(R.string.show_changes), onClick = show)
            .semantics { contentDescription = description }
            .padding(horizontal = 8.dp)
    ) {
        Text(
            "+${changes.added} \u2212${changes.removed}",
            style = KodosiType.caption,
            color = KodosiTheme.colors.inkMuted,
            maxLines = 1
        )
    }
}
