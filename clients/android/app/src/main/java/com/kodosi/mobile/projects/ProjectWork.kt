package com.kodosi.mobile.projects

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.people.BlockDialog
import com.kodosi.mobile.people.Person
import com.kodosi.mobile.people.ReportDialog
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.CheckRow
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiCard
import com.kodosi.mobile.ui.KodosiDialog
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.SectionTitle
import com.kodosi.mobile.ui.SelectableWords
import com.kodosi.mobile.ui.TextEntryDialog
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.snappy
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
fun ProjectTasks(model: AppModel, projectId: String, snapshot: ProjectSnapshot?, loading: Boolean) {
    val scope = rememberCoroutineScope()
    var creating by remember { mutableStateOf(false) }
    var selected by remember { mutableStateOf<String?>(null) }
    var closing by remember { mutableStateOf<ProjectTask?>(null) }
    val tasks = snapshot?.tasks.orEmpty()
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        item { KodosiTextButton(onClick = { creating = true }) { Text(stringResource(R.string.new_task)) } }
        if (loading && snapshot == null) {
            item(key = "loading") {
                ProgressCaption(
                    stringResource(R.string.loading),
                    Modifier.animateItem(fade(), snappy(), fade()).padding(24.dp)
                )
            }
        }
        if (snapshot != null && tasks.isEmpty()) {
            item(key = "empty") {
                Box(Modifier.animateItem(fade(), snappy(), fade())) {
                    EmptyState(stringResource(R.string.no_tasks), symbol = AppSymbol.TASKS)
                }
            }
        }
        for (closed in listOf(false, true)) {
            if (closed && tasks.any { it.closed }) {
                item(key = "closed") {
                    SectionTitle(stringResource(R.string.closed_tasks), Modifier.animateItem(fade(), snappy(), fade()))
                }
            }
            items(tasks.filter { it.closed == closed }, key = { it.id }) { task ->
                KodosiCard(
                    Modifier.animateItem(fade(), snappy(), fade()).fillMaxWidth(),
                    onClick = { selected = task.id }
                ) {
                    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(task.title, style = KodosiType.headline)
                        task.assignedName?.let {
                            Text(it, style = KodosiType.footnote, color = KodosiTheme.colors.inkMuted)
                        }
                        TaskActions(task, close = { closing = task }) { change ->
                            scope.launch { model.runAction { model.projects.updateTask(projectId, task, change) } }
                        }
                    }
                }
            }
        }
    }
    if (creating) NewTaskDialog(model, projectId, snapshot?.repositories.orEmpty(), { creating = false })
    val task = tasks.firstOrNull { it.id == selected }
    if (task != null) {
        KodosiDialog(
            onDismissRequest = { selected = null },
            title = { Text(task.title) },
            text = {
                Column(
                    Modifier.verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    SelectableWords(task.description)
                    task.note?.let {
                        SectionTitle(stringResource(R.string.result))
                        SelectableWords(it)
                    }
                    task.issue?.let { OpenIssue(it) }
                }
            },
            confirmButton = { KodosiTextButton(onClick = { selected = null }) { Text(stringResource(R.string.close)) } }
        )
    }
    closing?.let { closingTask ->
        TextEntryDialog(
            stringResource(R.string.close),
            stringResource(R.string.result),
            initial = closingTask.note.orEmpty(),
            action = stringResource(R.string.close),
            allowBlank = closingTask.note.isNullOrBlank(),
            dismiss = { closing = null }
        ) { model.projects.updateTask(projectId, closingTask, "close", it) }
    }
}

@Composable
private fun TaskActions(task: ProjectTask, close: () -> Unit, update: (String) -> Unit) {
    val issue = task.issue
    when {
        issue != null -> OpenIssue(issue)

        task.closed -> KodosiTextButton(onClick = { update("reopen") }) { Text(stringResource(R.string.reopen)) }

        else -> Row {
            if (task.assignedTo == null) {
                KodosiTextButton(onClick = { update("claim") }) { Text(stringResource(R.string.claim)) }
            } else {
                KodosiTextButton(onClick = { update("release") }) { Text(stringResource(R.string.release)) }
            }
            KodosiTextButton(onClick = close) { Text(stringResource(R.string.close)) }
        }
    }
}

@Composable
private fun OpenIssue(issue: ProjectIssue) {
    val links = LocalLinkOpener.current
    KodosiTextButton(onClick = { links.open(issue.url) }) { Text(stringResource(R.string.open_issue)) }
}

@Composable
private fun NewTaskDialog(
    model: AppModel,
    projectId: String,
    repositories: List<ProjectRepository>,
    dismiss: () -> Unit
) {
    val title = rememberTextFieldState()
    val description = rememberTextFieldState()
    var chosen by remember { mutableStateOf<Set<String>>(emptySet()) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    KodosiDialog(
        onDismissRequest = { if (!busy) dismiss() },
        title = {
            Column {
                Text(stringResource(R.string.new_task))
                error?.let { ErrorNote(it) }
            }
        },
        text = {
            LazyColumn(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                item {
                    KodosiField(
                        title,
                        enabled = !busy,
                        label = stringResource(R.string.name),
                        lineLimits = TextFieldLineLimits.SingleLine
                    )
                }
                item {
                    KodosiField(
                        description,
                        enabled = !busy,
                        label = stringResource(R.string.description),
                        lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = 3)
                    )
                }
                items(repositories, key = { it.id }) { repository ->
                    CheckRow(repository.name, repository.id in chosen, {
                        chosen = if (it) chosen + repository.id else chosen - repository.id
                    }, enabled = !busy, leading = { AppIcon(AppSymbol.REPOSITORY) })
                }
            }
        },
        confirmButton = {
            KodosiButton(enabled = !busy && title.text.isNotBlank(), onClick = {
                busy = true
                scope.launch {
                    try {
                        model.projects.createTask(projectId, title.text.toString(), description.text.toString(), chosen)
                        dismiss()
                    } catch (cancelled: CancellationException) {
                        throw cancelled
                    } catch (failure: Exception) {
                        error = failure.localizedMessage
                    } finally {
                        busy = false
                    }
                }
            }) { Text(stringResource(R.string.create)) }
        },
        dismissButton = {
            KodosiTextButton(enabled = !busy, onClick = dismiss) { Text(stringResource(R.string.cancel)) }
        }
    )
}

@Composable
fun ProjectRepositories(model: AppModel, projectId: String, snapshot: ProjectSnapshot?, loading: Boolean) {
    var adding by remember { mutableStateOf(false) }
    val links = LocalLinkOpener.current
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        item { KodosiTextButton(onClick = { adding = true }) { Text(stringResource(R.string.add_repository)) } }
        if (loading && snapshot == null) {
            item(key = "loading") {
                ProgressCaption(
                    stringResource(R.string.loading),
                    Modifier.animateItem(fade(), snappy(), fade()).padding(24.dp)
                )
            }
        }
        if (snapshot != null && snapshot.repositories.isEmpty()) {
            item(key = "empty") {
                Box(Modifier.animateItem(fade(), snappy(), fade())) {
                    EmptyState(stringResource(R.string.no_repositories), symbol = AppSymbol.REPOSITORY)
                }
            }
        }
        items(snapshot?.repositories.orEmpty(), key = { it.id }) { repository ->
            Box(Modifier.animateItem(fade(), snappy(), fade())) {
                ListLine(repository.name, subtitle = repository.url) {
                    KodosiTextButton(onClick = { links.open(repository.url) }) {
                        Text(stringResource(R.string.open_page))
                    }
                }
            }
        }
    }
    if (adding) {
        TextEntryDialog(
            stringResource(R.string.add_repository),
            stringResource(R.string.repository_address),
            action = stringResource(R.string.add_repository),
            dismiss = { adding = false }
        ) { model.projects.addRepository(projectId, it) }
    }
}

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
    var blocking by remember { mutableStateOf<Person?>(null) }
    var reporting by remember { mutableStateOf<Person?>(null) }
    val scope = rememberCoroutineScope()
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        if (owner) item { KodosiTextButton(onClick = { renaming = true }) { Text(stringResource(R.string.rename)) } }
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
                    KodosiTextButton(onClick = { removing = member }) { Text(stringResource(R.string.remove)) }
                }
                if (member.userId != account.userId) {
                    var actions by remember { mutableStateOf(false) }
                    Box {
                        ActionIcon(AppSymbol.MORE, R.string.more, { actions = true }, open = actions)
                        KodosiMenu(actions, { actions = false }) {
                            KodosiMenuItem(
                                text = { Text(stringResource(R.string.report), color = KodosiTheme.colors.danger) },
                                onClick = {
                                    actions = false
                                    reporting = member.person
                                }
                            )
                            KodosiMenuItem(
                                text = { Text(stringResource(R.string.block), color = KodosiTheme.colors.danger) },
                                onClick = {
                                    actions = false
                                    blocking = member.person
                                }
                            )
                        }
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
                KodosiTextButton(onClick = {
                    scope.launch { model.runAction { model.projects.invite(projectId, friend.userId) } }
                }) { Text(stringResource(R.string.invite)) }
            }
        }
        item {
            KodosiTextButton(
                onClick = { clearing = true },
                enabled = state.snapshots[projectId]?.messages?.isNotEmpty() == true
            ) {
                Text(stringResource(R.string.clear_chat))
            }
        }
        item {
            KodosiTextButton(onClick = { confirming = true }) {
                Text(
                    stringResource(if (owner) R.string.delete_project else R.string.leave_project),
                    color = KodosiTheme.colors.danger
                )
            }
        }
    }
    if (renaming) {
        TextEntryDialog(
            stringResource(R.string.rename),
            stringResource(R.string.name),
            project?.name.orEmpty(),
            dismiss = { renaming = false }
        ) { model.projects.rename(projectId, it) }
    }
    if (confirming) {
        ConfirmDialog(
            stringResource(if (owner) R.string.delete_project else R.string.leave_project),
            stringResource(if (owner) R.string.delete_project_message else R.string.leave_project_message),
            stringResource(if (owner) R.string.delete else R.string.leave_project),
            { confirming = false },
            {
                scope.launch {
                    model.runAction {
                        model.projects.leave(projectId, delete = owner)
                        confirming = false
                        left()
                    }
                }
            },
            destructive = true
        )
    }
    if (clearing) {
        ConfirmDialog(
            stringResource(R.string.clear_chat_title),
            stringResource(R.string.clear_chat_notice),
            stringResource(R.string.clear_chat),
            { clearing = false },
            {
                clearing = false
                scope.launch { model.runAction { model.projects.clearChat(projectId) } }
            },
            destructive = true
        )
    }
    removing?.let { member ->
        ConfirmDialog(stringResource(R.string.remove), member.name, stringResource(R.string.remove), {
            removing = null
        }, {
            scope.launch {
                model.runAction {
                    model.projects.removeMember(projectId, member.userId)
                    removing = null
                }
            }
        }, destructive = true)
    }
    blocking?.let { BlockDialog(model, it, dismiss = { blocking = null }) }
    reporting?.let { ReportDialog(model, it) { reporting = null } }
}
