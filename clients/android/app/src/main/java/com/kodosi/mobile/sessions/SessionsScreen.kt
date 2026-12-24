package com.kodosi.mobile.sessions

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.R
import com.kodosi.mobile.account.ComputerPower
import com.kodosi.mobile.machines.computerSymbol
import com.kodosi.mobile.people.Person
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.AvatarStack
import com.kodosi.mobile.ui.DarkColors
import com.kodosi.mobile.ui.HelperMarks
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.RowArrow
import com.kodosi.mobile.ui.ShareBadge
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.StatusSign
import com.kodosi.mobile.ui.Still
import com.kodosi.mobile.ui.UnreadMarkCard
import com.kodosi.mobile.ui.moving
import com.kodosi.mobile.ui.raised

@Composable
fun SessionsScreen(
    store: SessionStore,
    power: Map<String, ComputerPower>,
    wake: (String) -> Unit,
    online: Boolean,
    summaryFirst: Boolean,
    viewers: (RuntimeSession) -> List<Person>,
    open: (String) -> Unit,
    computer: (String) -> Unit,
    start: (NewSessionRequest) -> Unit
) {
    val colors = KodosiTheme.colors
    val state by store.state.collectAsStateWithLifecycle()
    val query = rememberTextFieldState()
    var folded by rememberSaveable { mutableStateOf(emptySet<String>()) }
    val agents = AgentKind.entries.associateWith { agentLabel(it) }
    val byId = state.sessions.associateBy { it.id }
    val search = SessionSearch(query.text.toString())
    val computers = if (search.asks) {
        state.computers.keeping { id -> byId[id]?.let { search.finds(it, agents.getValue(it.agent)) } == true }
    } else {
        state.computers
    }
    LazyColumn(
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp),
        modifier = Modifier.fillMaxSize().safeDrawingPadding()
    ) {
        item {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
                Text(
                    stringResource(R.string.sessions),
                    style = KodosiType.large,
                    color = colors.ink,
                    modifier = Modifier.weight(1f).padding(top = 24.dp, bottom = 14.dp).semantics { heading() }
                )
                ActionIcon(AppSymbol.ADD, R.string.new_session, { start(NewSessionRequest()) })
            }
        }
        item { SearchField(query) }
        for (group in computers) {
            val id = group.deviceId ?: continue
            val own = group.owner == null
            item(key = "computer-$id") {
                ComputerHeader(
                    group,
                    if (group.canStart) {
                        { start(NewSessionRequest(computer = id)) }
                    } else {
                        null
                    },
                    power[id].takeIf { own },
                    if (own && id in power) {
                        { computer(id) }
                    } else {
                        null
                    },
                    { wake(id) },
                    Modifier.moving(this)
                )
            }
            for (folder in group.folders) {
                if (folder.directory != null) {
                    item(key = "folder-${folder.id}") {
                        SpacedRow(
                            8.dp,
                            Modifier.moving(this).fillMaxWidth().heightIn(min = 48.dp)
                                .combinedClickable(
                                    onClick = {
                                        folded = if (folder.id in folded) folded - folder.id else folded + folder.id
                                    },
                                    onLongClick = if (group.canStart) {
                                        { start(NewSessionRequest(id, folder.directory)) }
                                    } else {
                                        null
                                    }
                                )
                        ) {
                            AppIcon(AppSymbol.FOLDER, tint = colors.inkFaint)
                            OneLine(
                                folder.name ?: folder.directory,
                                KodosiType.footnote,
                                colors.inkMuted,
                                Modifier.weight(1f)
                            )
                            if (folder.id in folded) {
                                Text(
                                    folder.sessionIds.size.toString(),
                                    style = KodosiType.caption,
                                    color = colors.inkFaint
                                )
                            }
                        }
                    }
                }
                if (folder.id !in folded || search.asks) {
                    items(folder.sessionIds.mapNotNull(byId::get), key = { it.id }) { session ->
                        SessionCard(
                            session,
                            online,
                            summaryFirst,
                            viewers(session),
                            showsFolder = false,
                            onClick = { open(session.id) },
                            modifier = Modifier.moving(this).padding(vertical = 5.dp),
                            markUnread = { store.markUnread(session.id, it) }
                        )
                    }
                }
            }
        }
        if (computers.isEmpty()) {
            item {
                when {
                    // Without a connection nothing comes that would be worth the wait.
                    !state.listed && online -> Box(
                        Modifier.fillMaxWidth().padding(top = 64.dp),
                        contentAlignment = Alignment.Center
                    ) {
                        KodosiSpinner(Modifier.size(22.dp))
                    }

                    search.asks -> Text(
                        stringResource(R.string.nothing_matches),
                        style = KodosiType.footnote,
                        color = colors.inkMuted,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.fillMaxWidth().padding(top = 40.dp)
                    )

                    else -> EmptySessions()
                }
            }
        }
    }
}

@Composable
private fun SearchField(query: TextFieldState) {
    KodosiField(
        query,
        placeholder = stringResource(R.string.search_sessions),
        lineLimits = TextFieldLineLimits.SingleLine,
        modifier = Modifier.fillMaxWidth(),
        leading = {
            AppIcon(AppSymbol.SEARCH, Modifier.size(18.dp))
        }
    )
}

@Composable
private fun ComputerHeader(
    group: SessionComputer,
    start: (() -> Unit)?,
    power: ComputerPower?,
    open: (() -> Unit)?,
    wake: () -> Unit,
    modifier: Modifier = Modifier
) {
    val colors = KodosiTheme.colors
    val title = group.title.orEmpty()
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = modifier.fillMaxWidth().padding(top = 18.dp, bottom = 4.dp)
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.weight(1f)
                .then(if (open != null) Modifier.clickable(onClick = open) else Modifier)
                .semantics(mergeDescendants = true) { heading() }
        ) {
            val friend = group.owner != null
            AppIcon(
                if (friend) AppSymbol.PERSON else computerSymbol(power?.system),
                Modifier.size(18.dp),
                tint = if (group.away) colors.inkFaint else colors.inkMuted,
                solid = friend
            )
            Spacer(Modifier.width(7.dp))
            OneLine(title, KodosiType.subhead, colors.inkMuted, Modifier.weight(1f))
            Spacer(Modifier.width(7.dp))
            Text(
                group.folders.sumOf {
                    it.sessionIds.size
                }.toString(),
                style = KodosiType.caption,
                color = colors.inkFaint
            )
            if (open != null) {
                Spacer(Modifier.width(6.dp))
                RowArrow()
            }
        }
        if (power?.waking == true) {
            Spacer(Modifier.width(10.dp))
            Text(stringResource(R.string.waking), style = KodosiType.caption, color = colors.inkMuted)
        } else if (power?.canWake == true) {
            val wakeName = stringResource(R.string.wake_named, title)
            KodosiTextButton(
                stringResource(R.string.wake_computer),
                Modifier.semantics { contentDescription = wakeName },
                onClick = wake
            )
        }
        if (start != null) ActionIcon(AppSymbol.ADD, R.string.new_session, start)
    }
}

@Composable
fun SessionCard(
    session: RuntimeSession,
    online: Boolean,
    summaryFirst: Boolean,
    viewers: List<Person>,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    inProject: Boolean = false,
    showsFolder: Boolean = true,
    markUnread: ((unread: Boolean) -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    UnreadMarkCard(session.unseen, markUnread, onClick, modifier.fillMaxWidth()) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.heightIn(min = 68.dp).padding(horizontal = 14.dp, vertical = 10.dp)
        ) {
            Box {
                AgentMark(
                    session.agent,
                    34.dp,
                    account = session.programAccount,
                    activity = when {
                        session.isWorking -> MarkActivity.WORKING
                        session.canOpen -> MarkActivity.AWAKE
                        else -> MarkActivity.ASLEEP
                    }
                )
                if (session.isShared && !inProject) {
                    ShareBadge(session.projectId, Modifier.align(Alignment.BottomEnd).offset(4.dp, 4.dp))
                }
            }
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                val (title, detail) = session.cardLines(online, summaryFirst)
                OneLine(title, KodosiType.subhead, if (session.canOpen) colors.ink else colors.inkMuted)
                SessionCaption(session, online, detail, showsFolder)
            }
            Spacer(Modifier.width(8.dp))
            SpacedRow(8.dp) {
                if (viewers.isNotEmpty()) AvatarStack(viewers, 20.dp, ring = colors.raised)
                if (session.helpers > 0) HelperMarks(session.agent, session.helpers, account = session.programAccount)
                when {
                    session.sign != null -> StatusSign(session.sign, 13.dp)

                    session.isTroubled -> Box(Modifier.size(6.dp).background(colors.caution, CircleShape))

                    inProject && !session.isOwner && session.ownerName != null ->
                        PersonAvatar(session.ownerName, session.ownerUserId ?: session.ownerName, 20.dp)
                }
            }
        }
    }
}

internal enum class CaptionState { OFFLINE, TROUBLED, RECONNECTING, CLOSING, NOTICE }

internal fun RuntimeSession.captionState(online: Boolean): CaptionState? {
    val troubled = isTroubled || connectionState == RuntimeSession.Connection.CONNECTING
    val reconnecting = status == RuntimeSession.Status.RECONNECTING
    val closing = status == RuntimeSession.Status.CLOSING
    val cutOff = unreachable(online) && (isConnected || troubled || reconnecting || closing)
    return when {
        hostOffline || cutOff -> CaptionState.OFFLINE
        troubled -> CaptionState.TROUBLED
        reconnecting -> CaptionState.RECONNECTING
        closing -> CaptionState.CLOSING
        message != null && isConnected -> CaptionState.NOTICE
        else -> null
    }
}

internal fun RuntimeSession.cardLines(online: Boolean, summaryFirst: Boolean): Pair<String, String?> {
    val summary = activity?.takeIf { summaryFirst && agent.isAgent && captionState(online) == null }
    return if (summary != null) summary to name else name to activity
}

@Composable
fun SessionCaption(
    session: RuntimeSession,
    online: Boolean,
    detail: String? = session.activity,
    showsFolder: Boolean = true
) {
    val (words, color) = captionOf(session, online, detail, showsFolder)
    OneLine(words, KodosiType.footnote, color)
}

@Composable
fun captionOf(
    session: RuntimeSession,
    online: Boolean,
    detail: String? = session.activity,
    showsFolder: Boolean = true
): Pair<String, Color> {
    val colors = KodosiTheme.colors
    return when (session.captionState(online)) {
        CaptionState.OFFLINE -> stringResource(R.string.offline) to colors.caution

        CaptionState.TROUBLED -> statusLabel(session) to if (session.isTroubled) colors.caution else colors.inkFaint

        CaptionState.RECONNECTING -> stringResource(R.string.reconnecting) to colors.caution

        CaptionState.CLOSING -> statusLabel(session) to colors.inkFaint

        CaptionState.NOTICE -> session.message.orEmpty() to colors.caution

        null -> (detail ?: session.folderName.takeIf { showsFolder } ?: agentLabel(session.agent)) to
            if (detail == null) colors.inkFaint else colors.inkMuted
    }
}

@Composable
fun statusLabel(session: RuntimeSession): String = when {
    session.connectionState == RuntimeSession.Connection.BLOCKED -> stringResource(R.string.no_access)

    session.status == RuntimeSession.Status.OFFLINE ->
        stringResource(
            R.string.host_offline,
            session.hostName ?: session.ownerName ?: stringResource(R.string.remote_computer)
        )

    session.connectionState == RuntimeSession.Connection.OFFLINE -> stringResource(R.string.not_connected)

    session.connectionState == RuntimeSession.Connection.CONNECTING -> stringResource(R.string.connecting)

    session.status == RuntimeSession.Status.RUNNING -> stringResource(R.string.running)

    session.status == RuntimeSession.Status.RECONNECTING -> stringResource(R.string.reconnecting)

    else -> stringResource(R.string.closing)
}

@Composable
fun agentLabel(kind: AgentKind): String = stringResource(kind.labelResource)

internal val AgentKind.labelResource: Int
    get() = when (this) {
        AgentKind.CLAUDE -> R.string.agent_claude
        AgentKind.CODEX -> R.string.agent_codex
        AgentKind.COPILOT -> R.string.agent_copilot
        AgentKind.CURSOR -> R.string.agent_cursor
        AgentKind.OPENCODE -> R.string.agent_opencode
        AgentKind.ANTIGRAVITY -> R.string.agent_antigravity
        AgentKind.SHELL -> R.string.agent_shell
    }

@Composable
private fun EmptySessions() {
    val colors = KodosiTheme.colors
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp),
        modifier = Modifier.fillMaxWidth().padding(top = 64.dp)
    ) {
        SessionsArt()
        Spacer(Modifier.size(6.dp))
        Text(
            stringResource(R.string.sessions_empty_title),
            style = KodosiType.headline,
            color = colors.ink,
            textAlign = TextAlign.Center
        )
        Text(
            stringResource(R.string.sessions_empty_message),
            style = KodosiType.callout,
            color = colors.inkMuted,
            textAlign = TextAlign.Center,
            modifier = Modifier.widthIn(max = 340.dp)
        )
    }
}

@Composable
private fun SessionsArt() {
    val colors = DarkColors
    val shape = RoundedCornerShape(Radius.tile)
    Box(Modifier.size(142.dp, 98.dp)) {
        Canvas(Modifier.size(128.dp, 84.dp).raised(colors, shape, fill = colors.terminal)) {
            repeat(3) { drawCircle(colors.hairline, 3.dp.toPx(), Offset((17 + it * 10).dp.toPx(), 17.dp.toPx())) }
            val prompt = Path().apply {
                moveTo(14.dp.toPx(), 34.dp.toPx())
                lineTo(19.dp.toPx(), 39.dp.toPx())
                lineTo(14.dp.toPx(), 44.dp.toPx())
            }
            drawPath(prompt, colors.inkMuted, style = Stroke(2.dp.toPx(), cap = StrokeCap.Round))
            drawRoundRect(
                colors.accent,
                Offset(26.dp.toPx(), 32.dp.toPx()),
                Size(8.dp.toPx(), 15.dp.toPx()),
                CornerRadius(1.dp.toPx())
            )
        }
        Still {
            AgentMark(
                AgentKind.CLAUDE,
                34.dp,
                activity = MarkActivity.WORKING,
                modifier = Modifier.align(Alignment.BottomEnd)
            )
        }
    }
}
