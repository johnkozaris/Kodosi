package com.kodosi.mobile.sessions

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.applying
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.rememberWork

internal fun RuntimeSession.changesAgent(): Boolean {
    val live = programLive ?: return false
    return canControl && (readsModels(live) || live.fast || live.permissions.isNotEmpty())
}

private fun RuntimeSession.readsModels(live: AgentLive) =
    isOwner && hostDeviceId != null && (live.model || live.effort || live.context)

/** What can still be changed in an agent that runs. */
@Composable
internal fun AgentSettingsSection(model: AppModel, session: RuntimeSession) {
    val live = session.programLive ?: return
    if (!session.changesAgent()) return
    val readsModels = session.readsModels(live)
    val waiting = session.programPending ?: AgentSettings()
    val current = (session.programSettings ?: AgentSettings()).applying(waiting)
    val models = rememberAgentModels(model, session, readsModels)
    val work = key(session.id, session.program) { rememberWork() }
    val rows = AgentRows(session.agent, models.catalog, current, waiting, !work.busy && session.canControl) { change ->
        work.start { model.sessions.act("session.agent", session, fields("change" to change.fields())) }
    }
    ListLine(agentLabel(session.agent), leading = { AgentMark(session.agent, 24.dp, account = session.programAccount) })
    if (readsModels && models.loading) ProgressCaption(stringResource(R.string.loading))
    if (live.model) rows.Model(models.onOpen)
    if (live.effort) rows.Effort()
    if (live.context) rows.ContextWindow()
    if (live.fast) rows.Fast()
    if (live.permissions.isNotEmpty()) {
        rows.Permissions(AgentPermissions.entries.filter { it in live.permissions || it == current.permissions })
    }
    if (live.keeps) {
        Text(
            stringResource(R.string.agent_keeps_settings, agentLabel(session.agent)),
            Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            style = KodosiType.footnote,
            color = KodosiTheme.colors.inkMuted
        )
    }
    (work.failure ?: models.failure)?.let {
        Column(Modifier.padding(horizontal = 16.dp)) {
            ErrorNote(it)
            if (readsModels && models.catalog == null) {
                KodosiTextButton(stringResource(R.string.try_again), onClick = models.retry)
            }
        }
    }
}
