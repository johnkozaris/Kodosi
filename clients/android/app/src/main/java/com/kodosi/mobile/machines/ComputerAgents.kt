package com.kodosi.mobile.machines

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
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
import com.kodosi.mobile.sessions.AgentKind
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
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** The scope is the page's: updates go on when this part scrolls away. */
@Composable
internal fun ComputerAgents(
    model: AppModel,
    launcher: Launcher,
    launched: LauncherState,
    agents: List<AgentInfo>,
    scope: CoroutineScope,
    terminal: (String) -> Unit
) {
    val colors = KodosiTheme.colors
    val failedTasks = agents.mapNotNull { info ->
        launched.tasks[info.agent]?.takeIf { it.status == "failed" && !it.message.isNullOrBlank() }
    }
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
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    BreathingDot(colors.glowOrange)
                    Text(
                        stringResource(R.string.checking_wake),
                        style = KodosiType.footnote,
                        color = colors.inkMuted
                    )
                }
            } else {
                KodosiTextButton(onClick = { scope.launch { launcher.checkUpdates(force = true) } }) {
                    Text(stringResource(R.string.check_for_updates))
                }
            }
            if (launched.updatableAgents.size > 1) {
                KodosiButton(
                    stringResource(R.string.update_all),
                    { scope.launch { launcher.updateAllAgents() } },
                    kind = ButtonKind.PRIMARY,
                    size = ButtonSize.SMALL
                )
            }
        }
        ListGroup {
            agents.forEach { AgentRow(launcher, launched, it, scope) }
        }
        failedTasks.forEach { task ->
            val message = task.message ?: return@forEach
            val command = task.command
            val next = if (command == null) R.string.try_again else R.string.run_in_session
            ErrorNote(message, Modifier.fillMaxWidth()) {
                KodosiButton(
                    stringResource(next),
                    {
                        scope.launch {
                            when {
                                command != null -> model.runAction {
                                    launcher.run(command)?.let(terminal)
                                }

                                task.kind == "install" -> launcher.installAgent(task.agent)

                                else -> launcher.updateAgent(task.agent)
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
private fun AgentRow(launcher: Launcher, launched: LauncherState, agent: AgentInfo, scope: CoroutineScope) {
    val colors = KodosiTheme.colors
    val kind = AgentKind.of(agent.agent)
    val label = agentLabel(kind)
    val update = launched.updates[agent.agent]
    val task = launched.tasks[agent.agent]
    val running = task?.status == "running"
    val hasUpdate = agent.installed && update?.updateAvailable == true && update.canUpdate
    val upToDate =
        agent.installed && update?.updateAvailable == false && launched.updatesChecked &&
            !update.installedVersion.isNullOrBlank() &&
            !update.latestVersion.isNullOrBlank()
    val subtitle = when {
        running && task.kind == "update" -> {
            val cur = update?.installedVersion
            val lat = update?.latestVersion
            if (!cur.isNullOrBlank() && !lat.isNullOrBlank() &&
                cur != lat
            ) {
                "$cur → $lat"
            } else {
                cur
            }
        }

        running -> null

        agent.installed -> {
            val cur = update?.installedVersion
            val lat = update?.latestVersion
            if (update?.updateAvailable == true && !cur.isNullOrBlank() &&
                !lat.isNullOrBlank()
            ) {
                "$cur → $lat"
            } else {
                cur
            }
        }

        else -> stringResource(R.string.not_installed)
    }
    val activity = when {
        running -> MarkActivity.WORKING
        agent.installed -> MarkActivity.AWAKE
        else -> MarkActivity.ASLEEP
    }
    ListLine(
        label,
        subtitle = subtitle,
        monoSubtitle = agent.installed && !subtitle.isNullOrBlank(),
        titleColor = if (agent.installed || running) colors.ink else colors.inkMuted,
        leading = { AgentMark(kind, 28.dp, activity = activity) }
    ) {
        if (running) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                BreathingDot(colors.glowOrange)
                Text(
                    stringResource(
                        if (task.kind ==
                            "install"
                        ) {
                            R.string.installing
                        } else {
                            R.string.updating
                        }
                    ),
                    style = KodosiType.footnote,
                    color = colors.inkMuted
                )
            }
        } else if (agent.installed) {
            if (hasUpdate ||
                (launched.updatesChecked && !upToDate && update?.canUpdate == true)
            ) {
                KodosiButton(
                    stringResource(R.string.update),
                    { scope.launch { launcher.updateAgent(agent.agent) } },
                    kind = ButtonKind.SECONDARY,
                    size = ButtonSize.SMALL
                )
            } else if (upToDate) {
                val upToDateLabel = stringResource(R.string.up_to_date)
                StatusSign(
                    StatusForm.DONE,
                    14.dp,
                    Modifier.semantics { contentDescription = upToDateLabel }
                )
            }
        } else {
            KodosiButton(
                stringResource(R.string.install),
                { scope.launch { launcher.installAgent(agent.agent) } },
                kind = ButtonKind.SECONDARY,
                size = ButtonSize.SMALL
            )
        }
    }
}
