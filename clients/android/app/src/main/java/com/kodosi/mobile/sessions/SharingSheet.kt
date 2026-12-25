package com.kodosi.mobile.sessions

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.people.Person
import com.kodosi.mobile.people.rememberViewers
import com.kodosi.mobile.projects.Project
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.AvatarStack
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.CheckRow
import com.kodosi.mobile.ui.ChoicePill
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.FittingLayout
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiSheet
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.OfflineNote
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.ProjectMark
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.Work
import com.kodosi.mobile.ui.rememberWork

@Composable
fun SharingSheet(model: AppModel, session: RuntimeSession, dismiss: () -> Unit, addFriend: () -> Unit) {
    val work = rememberWork()
    KodosiSheet(dismiss, work.busy) { close ->
        Box(Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, bottom = 20.dp)) {
            if (session.isOwner) {
                OwnerChoices(model, session, work, close, addFriend)
            } else {
                Column(verticalArrangement = Arrangement.spacedBy(18.dp)) {
                    About(model, session, work, close)
                    SharedBy(session)
                }
            }
        }
    }
}

/** The session, and who has it open now. */
@Composable
private fun About(model: AppModel, session: RuntimeSession, work: Work, close: () -> Unit) {
    val colors = KodosiTheme.colors
    Column(verticalArrangement = Arrangement.spacedBy(18.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            AgentMark(
                session.agent,
                34.dp,
                account = session.programAccount,
                activity = if (session.isWorking) MarkActivity.WORKING else MarkActivity.AWAKE
            )
            Column(Modifier.weight(1f).padding(start = 11.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                OneLine(
                    if (session.isOwner) stringResource(R.string.share_session, session.name) else session.name,
                    KodosiType.headline,
                    colors.ink,
                    Modifier.semantics { heading() }
                )
                SpacedRow(4.dp) {
                    AppIcon(AppSymbol.LOCK, Modifier.size(10.dp), tint = colors.inkMuted, solid = true)
                    Text(
                        stringResource(R.string.encrypted_end_to_end),
                        style = KodosiType.caption,
                        color = colors.inkMuted
                    )
                }
            }
            ActionIcon(AppSymbol.CLOSE, R.string.close, close, enabled = !work.busy)
        }
        val here = rememberViewers(model)(session)
        Unfolding(here.isNotEmpty()) {
            SpacedRow(8.dp) {
                AvatarStack(here, 22.dp, ring = colors.sheet, limit = 4)
                Text(stringResource(R.string.here_now), style = KodosiType.footnote, color = colors.inkMuted)
            }
        }
    }
}

/** Who can open the session beside its owner: a project, or some friends. */
private data class Audience(val projectId: String?, val people: Set<String>)

/** What sharing means and its key stay in view, whatever the number of projects and friends. */
@Composable
private fun OwnerChoices(model: AppModel, live: RuntimeSession, work: Work, close: () -> Unit, addFriend: () -> Unit) {
    // What was sent stays on the screen until the sheet is gone, whatever the session becomes meanwhile.
    var sent by remember { mutableStateOf<RuntimeSession?>(null) }
    val session = sent ?: live
    val had = Audience(session.projectId, session.sharedWith.toSet())
    var chosen by remember(session.id, session.incarnationId, had) { mutableStateOf(had) }
    FittingLayout(
        header = { About(model, live, work, close) },
        body = {
            Choices(model, had, chosen, enabled = sent == null, addFriend) { picked ->
                chosen = picked
                work.forgetFailure()
            }
        },
        keys = {
            Confirmation(model, had, chosen, work, saving = sent != null) {
                sent = session
                work.start {
                    try {
                        model.share(session, had, chosen)
                    } catch (failure: Exception) {
                        sent = null
                        throw failure
                    }
                    close()
                }
            }
        },
        space = 18.dp
    )
}

private suspend fun AppModel.share(session: RuntimeSession, had: Audience, chosen: Audience) {
    if (chosen.projectId != had.projectId) {
        sessions.attach(session, chosen.projectId)
    } else {
        sessions.act(
            "session.share",
            session,
            fields("userIds" to chosen.people.sorted(), "expectedUserIds" to had.people.sorted())
        )
    }
}

/** The projects and friends to choose from. */
@Composable
private fun Choices(
    model: AppModel,
    had: Audience,
    chosen: Audience,
    enabled: Boolean,
    addFriend: () -> Unit,
    choose: (Audience) -> Unit
) {
    val projects by model.projects.state.collectAsStateWithLifecycle()
    val people by model.people.state.collectAsStateWithLifecycle()
    Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(18.dp)) {
        Unfolding(projects.projects.isNotEmpty()) {
            ProjectPills(projects.projects, chosen.projectId, enabled) { choose(Audience(it, had.people)) }
        }
        Unfolding(chosen.projectId == null && had.projectId == null) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                SectionLabel(stringResource(R.string.friends))
                when {
                    !people.loaded -> ProgressCaption(stringResource(R.string.loading))

                    people.friends.isEmpty() -> ListGroup {
                        ListButton(onClick = addFriend, enabled = enabled) {
                            ListLine(
                                stringResource(R.string.add_friend),
                                leading = { IconTile(AppSymbol.PERSON_ADD, TileTint.blue) }
                            )
                        }
                    }

                    else -> Column {
                        people.friends.forEach { friend ->
                            FriendRow(friend, friend.userId in chosen.people, enabled) { on ->
                                val picked = if (on) chosen.people + friend.userId else chosen.people - friend.userId
                                choose(chosen.copy(people = picked))
                            }
                        }
                    }
                }
            }
        }
    }
}

/** What sharing means, and the key that does it. */
@Composable
private fun Confirmation(
    model: AppModel,
    had: Audience,
    chosen: Audience,
    work: Work,
    saving: Boolean,
    share: () -> Unit
) {
    val colors = KodosiTheme.colors
    val projects by model.projects.state.collectAsStateWithLifecycle()
    val people by model.people.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    // The project that the person picked is still there.
    val eligible = chosen.projectId == null || projects.projects.any { it.id == chosen.projectId }
    Column(verticalArrangement = Arrangement.spacedBy(18.dp)) {
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(stringResource(R.string.share_caption), style = KodosiType.caption, color = colors.inkFaint)
            Unfolding(chosen.projectId != null) {
                Text(
                    stringResource(R.string.share_project_caption),
                    style = KodosiType.caption,
                    color = colors.inkFaint
                )
            }
        }
        Unfolding(work.failure) {
            ErrorNote(it, Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite })
        }
        Unfolding(!account.online) { OfflineNote(model.account::retryConnection, Modifier.fillMaxWidth()) }
        KodosiButton(
            if (saving) stringResource(R.string.working) else saveTitle(had, chosen, projects.projects, people.friends),
            onClick = share,
            enabled = chosen != had && eligible && account.online && !saving,
            size = ButtonSize.LARGE,
            modifier = Modifier.fillMaxWidth()
        )
    }
}

/** The projects to share with. A press on the chosen one takes it back. */
@Composable
private fun ProjectPills(projects: List<Project>, chosen: String?, enabled: Boolean, choose: (String?) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel(stringResource(R.string.a_project))
        FlowRow(
            Modifier.selectableGroup(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            projects.forEach { project ->
                val selected = chosen == project.id
                ChoicePill(project.name, selected, enabled, choose = { choose(project.id.takeUnless { selected }) }) {
                    ProjectMark(project.id, 22.dp)
                }
            }
        }
    }
}

/** A friend whose identity changed can lose the session, but not get it. */
@Composable
private fun FriendRow(friend: Person, selected: Boolean, enabled: Boolean, choose: (Boolean) -> Unit) {
    val blocked = friend.identityChanged && !selected
    CheckRow(
        friend.name,
        selected,
        choose,
        modifier = Modifier.alpha(if (blocked) 0.5f else 1f),
        enabled = enabled && !blocked,
        subtitle = if (friend.identityChanged) stringResource(R.string.identity_changed) else "@${friend.handle}",
        leading = { Avatar(friend.name, friend.userId) }
    )
}

@Composable
private fun saveTitle(had: Audience, chosen: Audience, projects: List<Project>, friends: List<Person>): String {
    val single = chosen.people.singleOrNull()?.let { id -> friends.firstOrNull { it.userId == id }?.name }
    return when {
        chosen.projectId != had.projectId && chosen.projectId == null -> stringResource(R.string.stop_sharing)

        chosen.projectId != had.projectId -> projects.firstOrNull { it.id == chosen.projectId }?.name?.let {
            stringResource(R.string.share_with_project, it)
        } ?: stringResource(R.string.share_action)

        chosen == had && (chosen.projectId != null || chosen.people.isNotEmpty()) -> stringResource(R.string.shared)

        chosen.people.isEmpty() ->
            stringResource(if (had.people.isEmpty()) R.string.share_action else R.string.stop_sharing)

        single != null -> stringResource(R.string.share_with, single)

        else -> pluralStringResource(R.plurals.share_with_people, chosen.people.size, chosen.people.size)
    }
}

@Composable
private fun SharedBy(session: RuntimeSession) {
    val owner = session.ownerName ?: session.hostName ?: stringResource(R.string.remote_computer)
    ListGroup {
        ListLine(
            session.projectName?.let { stringResource(R.string.shared_by_in, owner, it) }
                ?: stringResource(R.string.shared_by, owner),
            leading = { Avatar(owner, session.ownerUserId ?: owner) }
        )
    }
}

@Composable
private fun Avatar(name: String, id: String) {
    Box(Modifier.clearAndSetSemantics {}) { PersonAvatar(name, id, 32.dp) }
}

@Composable
private fun SectionLabel(text: String) {
    Text(
        text,
        style = KodosiType.subhead,
        color = KodosiTheme.colors.inkMuted,
        modifier = Modifier.padding(start = 4.dp).semantics { heading() }
    )
}
