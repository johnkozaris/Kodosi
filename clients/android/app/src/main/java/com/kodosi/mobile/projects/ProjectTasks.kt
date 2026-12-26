package com.kodosi.mobile.projects

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.CheckRow
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.KodosiCard
import com.kodosi.mobile.ui.KodosiDialog
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.PullToLoad
import com.kodosi.mobile.ui.SectionTitle
import com.kodosi.mobile.ui.SelectableWords
import com.kodosi.mobile.ui.TextEntryDialog
import com.kodosi.mobile.ui.WorkDialog
import com.kodosi.mobile.ui.emptyRow
import com.kodosi.mobile.ui.loadingRow
import com.kodosi.mobile.ui.moving
import com.kodosi.mobile.ui.rememberWork

@Composable
fun ProjectTasks(model: AppModel, projectId: String, snapshot: ProjectSnapshot?, loading: Boolean) {
    var creating by remember { mutableStateOf(false) }
    var selected by remember { mutableStateOf<String?>(null) }
    var closing by remember { mutableStateOf<ProjectTask?>(null) }
    val tasks = snapshot?.tasks.orEmpty()
    PullToLoad({ model.projects.read(projectId) }, Modifier.fillMaxSize()) {
        LazyColumn(
            Modifier.fillMaxSize().padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            item { KodosiTextButton(stringResource(R.string.new_task)) { creating = true } }
            loadingRow(loading && snapshot == null)
            emptyRow(snapshot != null && tasks.isEmpty()) {
                EmptyState(stringResource(R.string.no_tasks), symbol = AppSymbol.TASKS)
            }
            for (closed in listOf(false, true)) {
                if (closed && tasks.any { it.closed }) {
                    item(key = "closed") {
                        SectionTitle(stringResource(R.string.closed_tasks), Modifier.moving(this))
                    }
                }
                items(tasks.filter { it.closed == closed }, key = { it.id }) { task ->
                    KodosiCard(
                        Modifier.moving(this).fillMaxWidth(),
                        onClick = { selected = task.id }
                    ) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(task.title, style = KodosiType.headline)
                            task.assignedName?.let {
                                Text(it, style = KodosiType.footnote, color = KodosiTheme.colors.inkMuted)
                            }
                            TaskActions(task, close = { closing = task }) { change ->
                                model.act { model.projects.updateTask(projectId, task, change) }
                            }
                        }
                    }
                }
            }
        }
    }
    if (creating) NewTaskDialog(model, projectId, snapshot?.repositories.orEmpty(), { creating = false })
    val task = tasks.firstOrNull { it.id == selected }
    if (task != null) {
        KodosiDialog(task.title, { selected = null }, keys = {
            KodosiTextButton(stringResource(R.string.close)) { selected = null }
        }) {
            SelectableWords(task.description)
            task.note?.let {
                SectionTitle(stringResource(R.string.result))
                SelectableWords(it)
            }
            task.issue?.let { OpenIssue(it) }
        }
    }
    closing?.let { closingTask ->
        TextEntryDialog(
            stringResource(R.string.close),
            stringResource(R.string.result),
            initial = closingTask.note.orEmpty(),
            action = stringResource(R.string.close),
            allowBlank = closingTask.note.isNullOrBlank(),
            close = { closing = null }
        ) { model.projects.updateTask(projectId, closingTask, "close", it) }
    }
}

@Composable
private fun TaskActions(task: ProjectTask, close: () -> Unit, update: (String) -> Unit) {
    val issue = task.issue
    when {
        issue != null -> OpenIssue(issue)

        task.closed -> KodosiTextButton(stringResource(R.string.reopen)) { update("reopen") }

        else -> Row {
            if (task.assignedTo == null) {
                KodosiTextButton(stringResource(R.string.claim)) { update("claim") }
            } else {
                KodosiTextButton(stringResource(R.string.release)) { update("release") }
            }
            KodosiTextButton(stringResource(R.string.close), onClick = close)
        }
    }
}

@Composable
private fun OpenIssue(issue: ProjectIssue) {
    val links = LocalLinkOpener.current
    KodosiTextButton(stringResource(R.string.open_issue)) { links.open(issue.url) }
}

@Composable
private fun NewTaskDialog(
    model: AppModel,
    projectId: String,
    repositories: List<ProjectRepository>,
    close: () -> Unit
) {
    val title = rememberTextFieldState()
    val description = rememberTextFieldState()
    var chosen by remember { mutableStateOf<Set<String>>(emptySet()) }
    val work = rememberWork()
    WorkDialog(
        stringResource(R.string.new_task),
        stringResource(R.string.create),
        work,
        close,
        start = {
            work.start {
                model.projects.createTask(projectId, title.text.toString(), description.text.toString(), chosen)
                close()
            }
        },
        ready = title.text.isNotBlank()
    ) {
        KodosiField(
            title,
            enabled = !work.busy,
            label = stringResource(R.string.name),
            lineLimits = TextFieldLineLimits.SingleLine
        )
        KodosiField(
            description,
            enabled = !work.busy,
            label = stringResource(R.string.description),
            lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = 3)
        )
        repositories.forEach { repository ->
            CheckRow(repository.name, repository.id in chosen, {
                chosen = if (it) chosen + repository.id else chosen - repository.id
            }, enabled = !work.busy, leading = { AppIcon(AppSymbol.REPOSITORY) })
        }
    }
}
