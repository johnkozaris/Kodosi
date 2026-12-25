package com.kodosi.mobile.projects

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.people.rememberViewers
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionCard
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.OfflineNote
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.emptyRow
import com.kodosi.mobile.ui.moving
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberWork
import com.kodosi.mobile.ui.tint

@Composable
fun ProjectSessions(model: AppModel, projectId: String, terminal: (String) -> Unit, start: (String) -> Unit) {
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val projects by model.projects.state.collectAsStateWithLifecycle()
    val people by model.people.state.collectAsStateWithLifecycle()
    val viewers = rememberViewers(model)
    var choosing by remember { mutableStateOf(false) }
    val work = rememberWork()
    val sessions = catalog.sessions.filter { it.projectId == projectId }
    val members = projects.projects.firstOrNull { it.id == projectId }?.members.orEmpty()
    val friendOnly = members.filter { it.friendOnlyTerminals > 0 }
    val mine = catalog.sessions.filter {
        it.isOwner && it.projectId != projectId && it.status != RuntimeSession.Status.CLOSING && !it.hidden
    }
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        item(key = "actions") {
            Column {
                FlowRow(itemVerticalAlignment = Alignment.CenterVertically) {
                    KodosiTextButton(stringResource(R.string.new_session)) { start(projectId) }
                    if (mine.isNotEmpty()) {
                        Box {
                            KodosiTextButton(
                                stringResource(R.string.add_my_session),
                                enabled = account.online && !work.busy
                            ) {
                                choosing = true
                            }
                            KodosiMenu(choosing, { choosing = false }) {
                                mine.forEach { session ->
                                    Item(
                                        session.name,
                                        detail = session.projectName?.let { stringResource(R.string.in_project, it) }
                                            ?: session.hostLabel,
                                        leading = {
                                            AgentMark(session.agent, 24.dp, account = session.programAccount)
                                        }
                                    ) { work.start { model.sessions.attach(session, projectId) } }
                                }
                            }
                        }
                    }
                }
                Unfolding(work.failure) {
                    ErrorNote(it, Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite })
                }
                Unfolding(!account.online && mine.isNotEmpty()) {
                    OfflineNote(model.account::retryConnection, Modifier.fillMaxWidth())
                }
            }
        }
        items(friendOnly, key = { "friendOnly-${it.userId}" }) { member ->
            FriendOnlyNote(
                member.name,
                asked = people.outgoing.any { it.userId == member.userId },
                add = { model.act { model.people.act("friends.befriend", member.handle) } },
                modifier = Modifier.moving(this).fillMaxWidth().padding(vertical = 5.dp)
            )
        }
        items(sessions, key = { it.id }) { session ->
            SessionCard(
                session,
                preferences.summaryFirst,
                viewers(session),
                onClick = { terminal(session.id) },
                inProject = true,
                modifier = Modifier.moving(this).padding(vertical = 5.dp)
            )
        }
        emptyRow(sessions.isEmpty()) {
            EmptyState(
                stringResource(R.string.no_sessions_yet),
                stringResource(R.string.project_sessions_caption),
                AppSymbol.TERMINAL
            )
        }
    }
}

@Composable
private fun FriendOnlyNote(name: String, asked: Boolean, add: () -> Unit, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    SpacedRow(
        10.dp,
        modifier
            .clip(RoundedCornerShape(Radius.md))
            .background(colors.raised)
            .padding(start = 14.dp, end = if (asked) 14.dp else 4.dp)
    ) {
        AppIcon(AppSymbol.FRIENDS, tint = colors.inkMuted)
        Text(
            stringResource(R.string.friend_only_sessions, name),
            Modifier.weight(1f).padding(vertical = 12.dp),
            style = KodosiType.footnote,
            color = colors.ink
        )
        if (asked) {
            Text(stringResource(R.string.request_sent), style = KodosiType.footnote, color = colors.inkMuted)
        } else {
            KodosiTextButton(stringResource(R.string.add_friend), onClick = add)
        }
    }
}
