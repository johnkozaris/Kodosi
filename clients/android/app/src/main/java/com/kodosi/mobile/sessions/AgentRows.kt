package com.kodosi.mobile.sessions

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.applying
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MenuPicker
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.SwitchRow
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.rememberWork
import com.kodosi.mobile.ui.tint

/** The settings of an agent as rows, for a session that starts and for one that runs. */
internal class AgentRows(
    private val agent: AgentKind,
    private val catalog: AgentModels?,
    private val settings: AgentSettings,
    /** What waits for the end of a turn. Null when nothing runs yet. The agent's own choice can be picked then. */
    private val waiting: AgentSettings?,
    private val enabled: Boolean,
    private val change: (AgentSettings) -> Unit
) {
    @Composable
    fun Model(open: (() -> Unit)?) {
        val models = catalog?.models ?: return
        if (models.isEmpty() && catalog.listed) return
        val shown = catalog.label(settings.model) ?: stringResource(R.string.default_value)
        val current = listOf(settings.model.orEmpty() to shown).takeIf { models.isEmpty() && waiting != null }
        Pick(
            R.string.model,
            AppSymbol.SPARKLE,
            agent.tint(),
            shown,
            settings.model,
            current ?: models.map { it.id to it.label },
            waits = waiting?.model != null,
            open = open
        ) { AgentSettings(model = it) }
    }

    @Composable
    fun Effort() {
        val levels = catalog?.levels(settings.model).orEmpty()
        if (levels.isEmpty()) return
        Pick(
            R.string.effort,
            AppSymbol.GAUGE,
            TileTint.amber,
            settings.effort?.let { effortLabel(it) } ?: stringResource(R.string.default_value),
            settings.effort,
            levels.map { it to effortLabel(it) },
            waits = waiting?.effort != null
        ) { AgentSettings(effort = it) }
    }

    @Composable
    fun ContextWindow() {
        val windows = catalog?.contexts(settings.model).orEmpty()
        if (windows.size < (if (waiting == null) 1 else 2)) return
        val window = windows.firstOrNull { it.id == settings.context }
        val own = stringResource(if (waiting == null) R.string.context_window_own else R.string.default_value)
        val costsMore = stringResource(R.string.context_window_costs_more)
        Pick(
            R.string.context_window,
            AppSymbol.CHIP,
            TileTint.purple,
            window?.label ?: own,
            settings.context,
            windows.map { it.id to it.label },
            waits = waiting?.context != null,
            subtitle = costsMore.takeIf { window?.costsMore == true },
            details = mapOf("" to own) + windows.filter { it.costsMore }.associate { it.id to costsMore },
            unset = R.string.automatic
        ) { AgentSettings(context = it) }
    }

    @Composable
    fun Fast() {
        val on = settings.fast == true
        SwitchRow(
            shown(stringResource(R.string.agent_fast), waiting?.fast != null),
            on,
            { change(AgentSettings(fast = it)) },
            leading = { Sign(AppSymbol.BOLT, agent.tint()) },
            subtitle = stringResource(R.string.agent_fast_detail),
            enabled = enabled
        )
    }

    @Composable
    fun Permissions(offered: List<AgentPermissions>) {
        val current = settings.permissions
        MenuPicker(
            stringResource(R.string.agent_permissions),
            shown(current?.label() ?: stringResource(R.string.default_value), waiting?.permissions != null),
            offered.map { it.name to it.label() },
            leading = { Sign((current ?: AgentPermissions.ASK).symbol, TileTint.orange) },
            enabled = enabled,
            details = offered.associate { it.name to it.detail(agent) }
        ) { name ->
            if (name != current?.name) change(AgentSettings(permissions = AgentPermissions.valueOf(name)))
        }
    }

    /** One setting. [unset] names the agent's own choice. */
    @Composable
    private fun Pick(
        @StringRes title: Int,
        symbol: AppSymbol,
        tint: Color,
        value: String,
        picked: String?,
        options: List<Pair<String, String>>,
        waits: Boolean,
        subtitle: String? = null,
        details: Map<String, String> = emptyMap(),
        open: (() -> Unit)? = null,
        @StringRes unset: Int = R.string.default_value,
        setting: (String) -> AgentSettings
    ) {
        val own = if (waiting == null) listOf("" to stringResource(unset)) else emptyList()
        MenuPicker(
            stringResource(title),
            shown(value, waits),
            own + options,
            leading = { Sign(symbol, tint) },
            enabled = enabled,
            subtitle = subtitle,
            details = details,
            onOpen = open
        ) { if (it != picked.orEmpty()) change(setting(it)) }
    }

    @Composable
    private fun Sign(symbol: AppSymbol, tint: Color) = if (waiting == null) IconTile(symbol, tint) else AppIcon(symbol)

    @Composable
    private fun shown(value: String, waits: Boolean): String =
        if (waits) stringResource(R.string.agent_after_turn, value) else value
}

@Composable
internal fun openingDetail(ownChat: Boolean, chat: Boolean): String = stringResource(
    when {
        ownChat && chat -> R.string.opens_in_own_chat_detail
        ownChat -> R.string.opens_in_own_terminal_detail
        chat -> R.string.opens_in_chat_detail
        else -> R.string.opens_in_terminal_detail
    }
)

internal val AgentPermissions.symbol: AppSymbol
    get() = when (this) {
        AgentPermissions.ASK -> AppSymbol.ASK
        AgentPermissions.AUTO -> AppSymbol.WAND
        AgentPermissions.UNRESTRICTED -> AppSymbol.UNRESTRICTED
    }

@Composable
internal fun AgentPermissions.label(): String = stringResource(
    when (this) {
        AgentPermissions.ASK -> R.string.agent_ask
        AgentPermissions.AUTO -> R.string.agent_auto
        AgentPermissions.UNRESTRICTED -> R.string.agent_unrestricted
    }
)

@Composable
internal fun AgentPermissions.detail(agent: AgentKind): String = stringResource(
    when (this) {
        AgentPermissions.ASK -> R.string.agent_ask_detail

        AgentPermissions.UNRESTRICTED -> R.string.agent_unrestricted_detail

        AgentPermissions.AUTO -> when (agent) {
            AgentKind.CLAUDE, AgentKind.CODEX, AgentKind.COPILOT -> R.string.agent_auto_check_detail
            AgentKind.ANTIGRAVITY -> R.string.agent_auto_safe_detail
            else -> R.string.agent_auto_detail
        }
    }
)

@Composable
internal fun AgentOutput.label(): String = stringResource(
    when (this) {
        AgentOutput.QUIET -> R.string.agent_quiet
        AgentOutput.STANDARD -> R.string.agent_standard
        AgentOutput.DETAILED -> R.string.agent_detailed
    }
)

@Composable
internal fun AgentOutput.detail(): String = stringResource(
    when (this) {
        AgentOutput.QUIET -> R.string.agent_quiet_detail
        AgentOutput.STANDARD -> R.string.agent_standard_detail
        AgentOutput.DETAILED -> R.string.agent_detailed_detail
    }
)

@Composable
internal fun effortLabel(id: String): String = when (id) {
    "none" -> stringResource(R.string.agent_effort_none)
    "minimal" -> stringResource(R.string.agent_effort_minimal)
    "low" -> stringResource(R.string.agent_effort_low)
    "medium" -> stringResource(R.string.agent_effort_medium)
    "high" -> stringResource(R.string.agent_effort_high)
    "xhigh" -> stringResource(R.string.agent_effort_xhigh)
    "max" -> stringResource(R.string.agent_effort_max)
    else -> id
}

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
