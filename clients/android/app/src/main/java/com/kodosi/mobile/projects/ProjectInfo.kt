package com.kodosi.mobile.projects

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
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

@Composable
fun ProjectInfo(model: AppModel, projectId: String, left: () -> Unit) {
    val state by model.projects.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val people by model.people.state.collectAsStateWithLifecycle()
    val detail = state.details[projectId]
    val project = model.projects.project(projectId)
    val owner = project != null && project.ownerUserId == account.userId
    var renaming by remember { mutableStateOf(false) }
    var confirming by remember(projectId, owner) { mutableStateOf(false) }
    var clearing by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf<ProjectMember?>(null) }
    val safety = remember { PersonSafety() }
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        if (owner) item { KodosiTextButton(stringResource(R.string.rename)) { renaming = true } }
        item { SectionTitle(stringResource(R.string.members)) }
        items(detail?.members.orEmpty(), key = { it.userId }) { member ->
            ListLine(
                member.name,
                subtitle = if (member.isOwner) stringResource(R.string.owner) else "@${member.handle}",
                leading = {
                    PersonAvatar(member.name, member.userId)
                }
            ) {
                if (owner && !member.isOwner) {
                    KodosiTextButton(stringResource(R.string.remove)) { removing = member }
                }
                if (member.userId != account.userId) {
                    MenuKey(AppSymbol.MORE, R.string.more) {
                        Item(stringResource(R.string.report), danger = true) { safety.report(member.person) }
                        Item(stringResource(R.string.block), danger = true) { safety.block(member.person) }
                    }
                }
            }
        }
        val invitable = if (owner) {
            people.friends.filter { friend -> detail?.members?.none { it.userId == friend.userId } == true }
        } else {
            emptyList()
        }
        if (owner) {
            item { SectionTitle(stringResource(R.string.invite_friends)) }
            if (invitable.isEmpty()) {
                item {
                    Text(
                        stringResource(
                            if (people.friends.isEmpty()) R.string.add_friends_to_invite else R.string.all_friends_here
                        ),
                        style = KodosiType.footnote,
                        color = KodosiTheme.colors.inkMuted,
                        modifier = Modifier.padding(14.dp)
                    )
                }
            }
        }
        items(invitable, key = { "friend-${it.userId}" }) { friend ->
            ListLine(friend.name, leading = { PersonAvatar(friend.name, friend.userId) }) {
                KodosiTextButton(stringResource(R.string.invite)) {
                    model.act { model.projects.invite(projectId, friend.userId) }
                }
            }
        }
        item {
            KodosiTextButton(
                stringResource(R.string.clear_chat),
                enabled = !state.snapshots[projectId]?.messages.isNullOrEmpty()
            ) { clearing = true }
        }
        item {
            val label = if (owner) R.string.delete_project else R.string.leave_project
            KodosiTextButton(stringResource(label), danger = true) { confirming = true }
        }
    }
    if (renaming) {
        TextEntryDialog(
            stringResource(R.string.rename),
            stringResource(R.string.name),
            project?.name.orEmpty(),
            close = { renaming = false }
        ) { model.projects.rename(projectId, it) }
    }
    if (confirming) {
        ConfirmDialog(
            stringResource(if (owner) R.string.delete_title else R.string.leave_title, project?.name.orEmpty()),
            stringResource(if (owner) R.string.delete_project_message else R.string.leave_project_message),
            stringResource(if (owner) R.string.delete_project else R.string.leave_project),
            { confirming = false },
            destructive = true
        ) {
            model.act {
                model.projects.leave(projectId, delete = owner)
                left()
            }
        }
    }
    if (clearing) {
        ConfirmDialog(
            stringResource(R.string.clear_chat_title),
            stringResource(R.string.clear_chat_notice),
            stringResource(R.string.clear_chat),
            { clearing = false },
            destructive = true
        ) { model.act { model.projects.clearChat(projectId) } }
    }
    removing?.let { member ->
        ConfirmDialog(
            stringResource(R.string.remove_title, member.name),
            stringResource(R.string.remove_member_message),
            stringResource(R.string.remove),
            { removing = null },
            destructive = true
        ) { model.act { model.projects.removeMember(projectId, member.userId) } }
    }
    safety.Questions(model)
}
