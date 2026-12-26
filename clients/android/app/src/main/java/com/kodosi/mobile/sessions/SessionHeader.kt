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
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.account.ComputerPower
import com.kodosi.mobile.canvas.CanvasKey
import com.kodosi.mobile.canvas.CanvasPart
import com.kodosi.mobile.people.Person
import com.kodosi.mobile.people.rememberViewers
import com.kodosi.mobile.terminal.TerminalView
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.AvatarStack
import com.kodosi.mobile.ui.FirstThatFits
import com.kodosi.mobile.ui.HelperMarks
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
import com.kodosi.mobile.ui.colors
import com.kodosi.mobile.ui.compactWindow
import com.kodosi.mobile.ui.computerSymbol
import com.kodosi.mobile.ui.fade

/** The row over a session: its name and place, its two faces, who is here, its canvas and its actions. */
@Composable
internal fun SessionTopRow(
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
    val compact = compactWindow()
    val twoFaces = session.face != null || chatting
    val hasCanvas = session.canvas?.isEmpty == false
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Box(Modifier.weight(1f)) {
            SessionHeader(
                session,
                leave,
                rename = rename,
                // A phone has room for one key beside the two faces, and the canvas shows the changes too.
                changes = session.changes.takeUnless { compact && twoFaces && (hasCanvas || composes) },
                showChanges = { showChanges(model, session, canvas) },
                system = session.hostDeviceId?.let { account.power[it]?.system },
                // On a phone they stand below the name, so it keeps its room, and no key moves when somebody comes.
                here = here.takeIf { compact }.orEmpty()
            )
        }
        if (composes) ActionIcon(AppSymbol.COMPOSE, R.string.compose, compose, enabled = session.canControl)
        if (twoFaces) FaceSwitch(chatting, pick)
        if (!compact) Visitors(here, 22.dp)
        if (hasCanvas) CanvasKey(model.canvas, session.id) { canvas(null) }
        actions()
    }
}

/** Who else has the session open. */
@Composable
private fun Visitors(here: List<Person>, size: Dp) {
    if (here.isEmpty()) return
    val words = stringResource(R.string.here_now_named, here.joinToString { it.name })
    AvatarStack(here, size, ring = KodosiTheme.colors.surface, words = words)
}

private fun showChanges(model: AppModel, session: RuntimeSession, canvas: (String?) -> Unit) =
    model.sessions.showChanges(session) {
        model.canvas.show(session.id, CanvasPart.FILES)
        canvas(null)
    }

/** What a person can do with the session. [view] is its terminal, while that is on the page. */
@Composable
internal fun SessionActions(
    model: AppModel,
    session: RuntimeSession,
    view: TerminalView?,
    back: () -> Unit,
    canvas: (String?) -> Unit,
    ask: (SessionPrompt) -> Unit,
    find: (() -> Unit)?
) {
    MenuKey(AppSymbol.MENU, R.string.session_actions) {
        find?.let { Item(stringResource(R.string.chat_find), choose = it) }
        session.changes?.let { changes ->
            Item(stringResource(R.string.show_changes), detail = changes.short) { showChanges(model, session, canvas) }
        }
        if (session.canControl || session.canvas?.browser != null) {
            Item(stringResource(R.string.wake_browser)) { canvas("browser") }
        }
        Item(stringResource(if (session.isOwner) R.string.share_menu else R.string.sharing)) {
            ask(SessionPrompt.SHARE)
        }
        if (session.isOwner) Item(stringResource(R.string.rename)) { ask(SessionPrompt.RENAME) }
        Item(stringResource(R.string.interrupt), enabled = session.canControl) {
            model.act { model.sessions.act("session.interrupt", session) }
        }
        Item(stringResource(R.string.close_session), enabled = session.canClose) { ask(SessionPrompt.CLOSE) }
        if (session.isOwner && session.hostOffline) {
            Item(stringResource(R.string.hide_session)) {
                model.act {
                    model.sessions.act("session.hide", session)
                    back()
                }
            }
        }
        if (session.canLeave) Item(stringResource(R.string.leave_session)) { ask(SessionPrompt.LEAVE) }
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
        val direct: Boolean,
        val system: ComputerPower.System?,
        val symbol: AppSymbol,
        val name: String?
    ) : HeaderLine
}

val ShellContext.Place.symbol: AppSymbol
    get() = if (kind == ShellContext.Kind.REMOTE) AppSymbol.SERVER else AppSymbol.CONTAINER

@Composable
internal fun SessionHeader(
    session: RuntimeSession,
    back: () -> Unit,
    rename: () -> Unit,
    changes: BranchChanges?,
    showChanges: () -> Unit,
    system: ComputerPower.System?,
    here: List<Person>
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
            val place = session.context?.place
            // The page below says how the connection is, with the key that tries again.
            val notice = session.notice.takeUnless { session.unreachable }
            val line = notice?.let { HeaderLine.Notice(it) } ?: HeaderLine.Place(
                session.hostLabel,
                session.direct,
                system,
                place?.symbol ?: AppSymbol.FOLDER,
                place?.name ?: session.folderName
            )
            SpacedRow(4.dp) {
                Visitors(here, 14.dp)
                Crossfade(line, animationSpec = fade(), label = "line") { shown ->
                    when (shown) {
                        is HeaderLine.Notice -> OneLine(shown.words, KodosiType.footnote, colors.caution)
                        is HeaderLine.Place -> PlaceLine(shown)
                    }
                }
            }
        }
        changes?.let { BranchChangesKey(it, showChanges) }
    }
}

/** What has no room as a whole is not there: first the folder goes, then the computer. */
@Composable
private fun PlaceLine(place: HeaderLine.Place) {
    val computer = if (place.direct) "${place.host} · ${stringResource(R.string.straight_connection)}" else place.host
    FirstThatFits(
        listOf(
            { PlaceWords(place, computer, place.name) },
            { PlaceWords(place, computer, null) },
            { PlaceWords(place, place.host, null) }
        ),
        Modifier.clearAndSetSemantics { contentDescription = listOfNotNull(computer, place.name).joinToString() }
    )
}

@Composable
private fun PlaceWords(place: HeaderLine.Place, computer: String, name: String?) {
    val colors = KodosiTheme.colors
    SpacedRow(4.dp) {
        AppIcon(computerSymbol(place.system), Modifier.size(10.dp), tint = colors.inkFaint)
        OneLine(computer, KodosiType.caption, colors.inkFaint)
        if (name != null) {
            AppIcon(AppSymbol.FORWARD, Modifier.size(7.dp), tint = colors.inkFaint)
            AppIcon(place.symbol, Modifier.size(10.dp))
            OneLine(name, KodosiType.caption, colors.inkMuted)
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
            changes.short,
            style = KodosiType.caption,
            color = KodosiTheme.colors.inkMuted,
            maxLines = 1
        )
    }
}
