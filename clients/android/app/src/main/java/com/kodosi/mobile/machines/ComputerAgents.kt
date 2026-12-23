package com.kodosi.mobile.machines

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.AgentInfo
import com.kodosi.mobile.sessions.AgentTask
import com.kodosi.mobile.sessions.AgentUpdateInfo
import com.kodosi.mobile.sessions.Launcher
import com.kodosi.mobile.sessions.LauncherState
import com.kodosi.mobile.sessions.StatusForm
import com.kodosi.mobile.sessions.agentLabel
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.BreathingDot
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.StatusSign

/** The agents of a computer. What a person starts here goes on when they leave the page. */
@Composable
internal fun ComputerAgents(model: AppModel, launcher: Launcher, launched: LauncherState, terminal: (String) -> Unit) {
    val colors = KodosiTheme.colors
    val tasks = launched.tasks
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(
            Modifier.fillMaxWidth().padding(start = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Text(
                stringResource(R.string.computer_agents),
                style = KodosiType.subhead,
                color = colors.inkMuted,
                modifier = Modifier.weight(1f)
            )
            if (launched.checkingUpdates) {
                Busy(R.string.checking_wake)
            } else {
                KodosiTextButton(stringResource(R.string.check_for_updates)) {
                    model.act { launcher.checkUpdates(force = true) }
                }
            }
            if (launched.updatableAgents.size > 1) {
                KodosiButton(
                    stringResource(R.string.update_all),
                    { model.act { launcher.updateAllAgents() } },
                    kind = ButtonKind.PRIMARY,
                    size = ButtonSize.SMALL
                )
            }
        }
        ListGroup {
            launched.allAgents.sortedByDescending { it.installed || tasks[it.agent]?.running == true }.forEach { info ->
                AgentRow(info, launched.updates?.get(info.agent), tasks[info.agent]) { kind ->
                    model.act { launcher.startTask(info.agent, kind) }
                }
            }
        }
        launched.allAgents.mapNotNull { tasks[it.agent] }.forEach { task ->
            val message = task.message?.takeIf { task.failed && it.isNotBlank() } ?: return@forEach
            val command = task.command
            ErrorNote(message, Modifier.fillMaxWidth()) {
                KodosiButton(
                    stringResource(if (command == null) R.string.try_again else R.string.run_in_session),
                    {
                        model.act {
                            if (command == null) {
                                launcher.startTask(task.agent, task.kind)
                            } else {
                                launcher.run(command)?.let(terminal)
                            }
                        }
                    },
                    kind = ButtonKind.SECONDARY,
                    size = ButtonSize.SMALL
                )
            }
        }
    }
}

@Composable
private fun AgentRow(agent: AgentInfo, update: AgentUpdateInfo?, task: AgentTask?, start: (AgentTask.Kind) -> Unit) {
    val colors = KodosiTheme.colors
    val running = task?.running == true
    val from = update?.installedVersion?.takeIf { it.isNotBlank() }
    val to = update?.latestVersion?.takeIf { it.isNotBlank() }
    val current = update?.updateAvailable == false && from != null && to != null
    val versions = if (from != null && to != null && from != to && (running || update.updateAvailable)) {
        "$from \u2192 $to"
    } else {
        from
    }
    val subtitle = when {
        running -> versions.takeIf { task.kind == AgentTask.Kind.UPDATE }
        agent.installed -> versions
        else -> stringResource(R.string.not_installed)
    }
    ListLine(
        agentLabel(agent.kind),
        subtitle = subtitle,
        monoSubtitle = agent.installed && subtitle != null,
        titleColor = if (agent.installed || running) colors.ink else colors.inkMuted,
        leading = {
            AgentMark(
                agent.kind,
                28.dp,
                activity = when {
                    running -> MarkActivity.WORKING
                    agent.installed -> MarkActivity.AWAKE
                    else -> MarkActivity.ASLEEP
                }
            )
        }
    ) {
        when {
            running -> Busy(
                if (task.kind == AgentTask.Kind.INSTALL) R.string.installing else R.string.updating
            )

            !agent.installed -> TaskKey(R.string.install) { start(AgentTask.Kind.INSTALL) }

            update?.canUpdate == true && !current -> TaskKey(R.string.update) { start(AgentTask.Kind.UPDATE) }

            current -> {
                val words = stringResource(R.string.up_to_date)
                StatusSign(StatusForm.DONE, 14.dp, Modifier.semantics { contentDescription = words })
            }
        }
    }
}

@Composable
private fun TaskKey(@StringRes title: Int, start: () -> Unit) =
    KodosiButton(stringResource(title), start, kind = ButtonKind.SECONDARY, size = ButtonSize.SMALL)

@Composable
private fun Busy(@StringRes words: Int) {
    val colors = KodosiTheme.colors
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        BreathingDot(colors.glowOrange)
        Text(stringResource(words), style = KodosiType.footnote, color = colors.inkMuted)
    }
}
