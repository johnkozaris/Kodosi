package com.kodosi.mobile.projects

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.people.Person
import com.kodosi.mobile.people.PersonSafety
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MenuKey
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.SectionTitle
import com.kodosi.mobile.ui.TextEntryDialog

/** What the page asks the person, one thing at a time. */
private sealed interface ProjectPrompt {
    data object Rename : ProjectPrompt

    data object Clear : ProjectPrompt

    /** Its owner deletes it instead. */
    data object Leave : ProjectPrompt

    data class Remove(val member: ProjectMember) : ProjectPrompt
}

@Composable
fun ProjectInfo(model: AppModel, projectId: String, left: () -> Unit) {
    val state by model.projects.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val people by model.people.state.collectAsStateWithLifecycle()
    val project = model.projects.project(projectId)
    val owner = project != null && project.ownerUserId == account.userId
    var prompt by remember(projectId, owner) { mutableStateOf<ProjectPrompt?>(null) }
    // Whom the owner invited since this page opened.
    var invited by remember(projectId) { mutableStateOf(emptySet<String>()) }
    val safety = remember { PersonSafety() }
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        if (owner) item { KodosiTextButton(stringResource(R.string.rename)) { prompt = ProjectPrompt.Rename } }
        item { SectionTitle(stringResource(R.string.members)) }
        items(project?.members.orEmpty(), key = { it.userId }) { member ->
            ListLine(
                member.name,
                subtitle = if (member.isOwner) stringResource(R.string.owner) else "@${member.handle}",
                leading = { PersonAvatar(member.name, member.userId) }
            ) {
                if (owner && !member.isOwner) {
                    KodosiTextButton(stringResource(R.string.remove)) { prompt = ProjectPrompt.Remove(member) }
                }
                if (member.userId != account.userId) {
                    MenuKey(AppSymbol.MORE, R.string.more) {
                        Item(stringResource(R.string.report), danger = true) { safety.report(member.person) }
                        Item(stringResource(R.string.block), danger = true) { safety.block(member.person) }
                    }
                }
            }
        }
        if (owner) {
            inviteFriends(people.friends, project, invited) { friend ->
                model.act {
                    model.projects.invite(projectId, friend.userId)
                    invited += friend.userId
                }
            }
        }
        item {
            KodosiTextButton(
                stringResource(R.string.clear_chat),
                enabled = !state.snapshots[projectId]?.messages.isNullOrEmpty()
            ) { prompt = ProjectPrompt.Clear }
        }
        item {
            val label = if (owner) R.string.delete_project else R.string.leave_project
            KodosiTextButton(stringResource(label), danger = true) { prompt = ProjectPrompt.Leave }
        }
    }
    ProjectPrompts(model, projectId, project?.name.orEmpty(), owner, prompt, { prompt = null }, left)
    safety.Questions(model)
}

/** The friends of the owner who are not in the project yet. */
private fun LazyListScope.inviteFriends(
    friends: List<Person>,
    project: Project,
    invited: Set<String>,
    invite: (Person) -> Unit
) {
    val invitable = friends.filter { friend -> project.members.none { it.userId == friend.userId } }
    item { SectionTitle(stringResource(R.string.invite_friends)) }
    if (invitable.isEmpty()) {
        val why = if (friends.isEmpty()) R.string.add_friends_to_invite else R.string.all_friends_here
        item {
            Text(
                stringResource(why),
                style = KodosiType.footnote,
                color = KodosiTheme.colors.inkMuted,
                modifier = Modifier.padding(14.dp)
            )
        }
    }
    items(invitable, key = { "friend-${it.userId}" }) { friend ->
        val sent = friend.userId in invited
        ListLine(friend.name, leading = { PersonAvatar(friend.name, friend.userId) }) {
            KodosiTextButton(stringResource(if (sent) R.string.invited else R.string.invite), enabled = !sent) {
                invite(friend)
            }
        }
    }
}

@Composable
private fun ProjectPrompts(
    model: AppModel,
    project: String,
    name: String,
    owner: Boolean,
    prompt: ProjectPrompt?,
    dismiss: () -> Unit,
    left: () -> Unit
) = when (prompt) {
    ProjectPrompt.Rename -> TextEntryDialog(
        stringResource(R.string.rename),
        stringResource(R.string.name),
        name,
        close = dismiss
    ) { model.projects.rename(project, it) }

    ProjectPrompt.Clear -> ConfirmDialog(
        stringResource(R.string.clear_chat_title),
        stringResource(R.string.clear_chat_notice),
        stringResource(R.string.clear_chat),
        dismiss,
        destructive = true
    ) { model.act { model.projects.clearChat(project) } }

    ProjectPrompt.Leave -> ConfirmDialog(
        stringResource(if (owner) R.string.delete_title else R.string.leave_title, name),
        stringResource(if (owner) R.string.delete_project_message else R.string.leave_project_message),
        stringResource(if (owner) R.string.delete_project else R.string.leave_project),
        dismiss,
        destructive = true
    ) {
        model.act {
            model.projects.leave(project, delete = owner)
            left()
        }
    }

    is ProjectPrompt.Remove -> ConfirmDialog(
        stringResource(R.string.remove_title, prompt.member.name),
        stringResource(R.string.remove_member_message),
        stringResource(R.string.remove),
        dismiss,
        destructive = true
    ) { model.act { model.projects.removeMember(project, prompt.member.userId) } }

    null -> Unit
}
