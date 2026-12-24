package com.kodosi.mobile.machines

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.launcher.AgentInfo
import com.kodosi.mobile.launcher.AgentTask
import com.kodosi.mobile.launcher.Launcher
import com.kodosi.mobile.launcher.LauncherState
import com.kodosi.mobile.sessions.SessionSign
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
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.StatusSign

/** The agents of a computer. What a person starts here goes on when they leave the page. */
@Composable
internal fun ComputerAgents(model: AppModel, launcher: Launcher, launched: LauncherState, terminal: (String) -> Unit) {
    val colors = KodosiTheme.colors
    val updatable = launched.allAgents.filter { it.takesUpdate }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SpacedRow(8.dp, Modifier.fillMaxWidth().padding(start = 4.dp)) {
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
                    model.act { launcher.checkUpdates() }
                }
            }
            if (updatable.size > 1) {
                KodosiButton(
                    stringResource(R.string.update_all),
                    { updatable.forEach { model.act { launcher.setUp(it.agent, AgentTask.Kind.UPDATE) } } },
                    kind = ButtonKind.PRIMARY,
                    size = ButtonSize.SMALL
                )
            }
        }
        ListGroup {
            launched.allAgents.sortedByDescending { it.installed || it.setsUp }.forEach { info ->
                AgentRow(info) { kind -> model.act { launcher.setUp(info.agent, kind) } }
            }
        }
        launched.allAgents.forEach { info ->
            val task = info.task ?: return@forEach
            val failure = task.failure ?: return@forEach
            ErrorNote(failure.message, Modifier.fillMaxWidth()) {
                KodosiButton(
                    stringResource(if (failure.command == null) R.string.try_again else R.string.run_in_session),
                    {
                        model.act {
                            if (failure.command == null) {
                                launcher.setUp(info.agent, task.kind)
                            } else {
                                launcher.run(failure.command)?.let(terminal)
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
private fun AgentRow(agent: AgentInfo, setUp: (AgentTask.Kind) -> Unit) {
    val colors = KodosiTheme.colors
    val update = agent.update
    val current = update?.updateAvailable == false && update.installedVersion != null && update.latestVersion != null
    val subtitle = when {
        !agent.installed -> if (agent.setsUp) null else stringResource(R.string.not_installed)
        update?.updateAvailable == true -> "${update.installedVersion} \u2192 ${update.latestVersion}"
        else -> update?.installedVersion
    }
    ListLine(
        agentLabel(agent.kind),
        subtitle = subtitle,
        monoSubtitle = agent.installed && subtitle != null,
        titleColor = if (agent.installed || agent.setsUp) colors.ink else colors.inkMuted,
        leading = {
            AgentMark(
                agent.kind,
                28.dp,
                activity = when {
                    agent.setsUp -> MarkActivity.WORKING
                    agent.installed -> MarkActivity.AWAKE
                    else -> MarkActivity.ASLEEP
                }
            )
        }
    ) {
        when {
            agent.setsUp -> Busy(
                if (agent.task?.kind == AgentTask.Kind.INSTALL) R.string.installing else R.string.updating
            )

            !agent.installed -> TaskKey(R.string.install) { setUp(AgentTask.Kind.INSTALL) }

            current -> {
                val words = stringResource(R.string.up_to_date)
                StatusSign(SessionSign.DONE, 14.dp, Modifier.semantics { contentDescription = words })
            }

            update?.canUpdate == true -> TaskKey(R.string.update) { setUp(AgentTask.Kind.UPDATE) }
        }
    }
}

@Composable
private fun TaskKey(@StringRes title: Int, start: () -> Unit) =
    KodosiButton(stringResource(title), start, kind = ButtonKind.SECONDARY, size = ButtonSize.SMALL)

@Composable
private fun Busy(@StringRes words: Int) {
    val colors = KodosiTheme.colors
    SpacedRow(6.dp) {
        BreathingDot(colors.glowOrange)
        Text(stringResource(words), style = KodosiType.footnote, color = colors.inkMuted)
    }
}
