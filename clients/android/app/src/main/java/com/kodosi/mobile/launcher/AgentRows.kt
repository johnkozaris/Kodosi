package com.kodosi.mobile.launcher

import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.MenuPicker
import com.kodosi.mobile.ui.SwitchRow
import com.kodosi.mobile.ui.TileTint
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
        val models = catalog?.models.orEmpty()
        if (models.isEmpty() && open == null) return
        val shown = models.firstOrNull { it.id == settings.model }?.label ?: settings.model
            ?: stringResource(R.string.default_value)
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
            settings.effort?.let { effortLabel(it) } ?: stringResource(R.string.automatic),
            settings.effort,
            levels.map { it to effortLabel(it) },
            waits = waiting?.effort != null,
            unset = R.string.automatic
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
