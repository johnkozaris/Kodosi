package com.kodosi.mobile.sessions

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.account.AccountState
import com.kodosi.mobile.account.Device
import com.kodosi.mobile.chat.UsageRing
import com.kodosi.mobile.chat.tint
import com.kodosi.mobile.chat.usageWindow
import com.kodosi.mobile.machines.computerSymbol
import com.kodosi.mobile.projects.ProjectStore
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.ChoicePill
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.Fading
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiSheet
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.Loading
import com.kodosi.mobile.ui.MenuPicker
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.RowArrow
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.Work
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.percentWords
import com.kodosi.mobile.ui.rememberLoading
import com.kodosi.mobile.ui.rememberWakeGate
import com.kodosi.mobile.ui.rememberWork
import com.kodosi.mobile.ui.terminalTile
import com.kodosi.mobile.ui.tint

data class NewSessionRequest(
    val computer: String? = null,
    val folder: String? = null,
    val project: String? = null,
    val chatOnly: Boolean = false
)

/** What a person has chosen for a new session so far. */
@Stable
private class NewSession(request: NewSessionRequest) {
    val chatOnly = request.chatOnly
    var computer by mutableStateOf(request.computer)
    var project by mutableStateOf(request.project)
    var folders by mutableStateOf(
        if (request.computer != null &&
            request.folder != null
        ) {
            mapOf(request.computer to request.folder)
        } else {
            emptyMap()
        }
    )
    val prompt = TextFieldState()
}

private enum class FolderPage { RECENTS, BROWSE }

private sealed interface LaunchStep {
    data object Offline : LaunchStep

    data object NoComputer : LaunchStep

    data class Away(val computer: String) : LaunchStep

    data class Folders(val launcher: Launcher) : LaunchStep

    data class Programs(val launcher: Launcher) : LaunchStep
}

@Composable
fun NewSessionSheet(model: AppModel, request: NewSessionRequest, dismiss: () -> Unit, started: (String) -> Unit) {
    val account by model.account.state.collectAsStateWithLifecycle()
    val draft = remember(request) { NewSession(request) }
    val last = model.preferences.launchComputer
    SideEffect(account.computers) {
        val online = account.computers.map { it.deviceId }
        if (draft.computer == null) draft.computer = last.takeIf { it in online } ?: online.firstOrNull()
    }
    val chosen = account.computers.firstOrNull { it.deviceId == draft.computer }
    val launcher = chosen?.let { model.launcher(it.deviceId) }
    val loading = rememberLoading(launcher, account.online) {
        if (launcher != null && account.online) {
            launcher.agents(force = true)
            launcher.folders()
            launcher.usage()
        }
    }
    val work = rememberWork()
    val wakeGate = rememberWakeGate(model.preferences)
    val wake: (String) -> Unit = { wakeGate { model.account.wakeComputer(it) } }
    val recent = launcher?.state?.collectAsStateWithLifecycle()?.value?.folders?.recent
    var opened by remember(launcher) { mutableStateOf<FolderPage?>(null) }
    val page = if (opened == FolderPage.RECENTS && recent?.isEmpty() == true) FolderPage.BROWSE else opened
    fun back() {
        opened = FolderPage.RECENTS.takeIf { page == FolderPage.BROWSE && !recent.isNullOrEmpty() }
    }
    val short = compactIme()
    val step = when {
        !account.online -> LaunchStep.Offline
        launcher != null -> if (page == null) LaunchStep.Programs(launcher) else LaunchStep.Folders(launcher)
        else -> draft.computer?.let(LaunchStep::Away) ?: LaunchStep.NoComputer
    }
    KodosiSheet(dismiss, work.busy) { close ->
        BackHandler(page != null, ::back)
        Column(Modifier.fillMaxWidth().imePadding().fillMaxHeight(0.94f)) {
            if (!short) {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    Fading(page, Modifier.weight(1f), Alignment.CenterStart, key = { it != null }) { shown ->
                        SheetTitle(
                            when (shown) {
                                null -> stringResource(R.string.new_session)
                                FolderPage.RECENTS -> stringResource(R.string.recent_folders)
                                FolderPage.BROWSE -> chosen?.label ?: stringResource(R.string.folder)
                            },
                            ::back.takeIf { shown != null }
                        )
                    }
                    KodosiTextButton(stringResource(R.string.cancel), enabled = !work.busy, onClick = close)
                }
            }
            Fading(step, Modifier.weight(1f), key = { it::class }) { shown ->
                when (shown) {
                    LaunchStep.Offline -> EmptyState(
                        stringResource(R.string.offline),
                        stringResource(R.string.session_opens_when_connection_back),
                        AppSymbol.COMPUTER
                    ) {
                        KodosiButton(stringResource(R.string.try_again), onClick = model.account::retryConnection)
                    }

                    LaunchStep.NoComputer -> EmptyState(
                        stringResource(R.string.no_computer),
                        stringResource(R.string.no_computer_message),
                        AppSymbol.COMPUTER
                    ) {
                        account.asleep.forEach { device ->
                            KodosiButton(
                                wakeName(account, device),
                                onClick = { wake(device.deviceId) },
                                kind = ButtonKind.SECONDARY,
                                enabled = account.power[device.deviceId]?.waking != true
                            )
                        }
                    }

                    is LaunchStep.Away -> Box(Modifier.fillMaxSize().padding(20.dp)) {
                        ListGroup {
                            ComputerPicker(account, shown.computer, !work.busy, wake) { draft.computer = it }
                        }
                    }

                    is LaunchStep.Folders -> FolderStep(
                        shown.launcher,
                        page == FolderPage.RECENTS,
                        launchFolder(model, draft, shown.launcher),
                        loading,
                        browse = { opened = FolderPage.BROWSE }
                    ) {
                        draft.folders += shown.launcher.computer to it
                        opened = null
                    }

                    is LaunchStep.Programs -> ProgramStep(
                        model,
                        draft,
                        shown.launcher,
                        loading,
                        work,
                        short,
                        openFolders = { opened = FolderPage.RECENTS },
                        computer = {
                            ComputerPicker(account, shown.launcher.computer, !work.busy, wake) { draft.computer = it }
                        }
                    ) { id ->
                        dismiss()
                        started(id)
                    }
                }
            }
        }
    }
}

@Composable
private fun SheetTitle(title: String, back: (() -> Unit)?) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        if (back != null) ActionIcon(AppSymbol.BACK, R.string.back, back)
        Text(
            title,
            style = KodosiType.title,
            color = KodosiTheme.colors.ink,
            maxLines = 1,
            overflow = TextOverflow.MiddleEllipsis
        )
    }
}

@Composable
private fun launchFolder(model: AppModel, draft: NewSession, launcher: Launcher): String? {
    val state by launcher.state.collectAsStateWithLifecycle()
    return draft.folders[launcher.computer] ?: model.preferences.launchFolder(launcher.computer)
        ?: state.folders?.recent?.firstOrNull()
}

@Composable
private fun wakeName(account: AccountState, device: Device): String {
    val waking = account.power[device.deviceId]?.waking == true
    return stringResource(if (waking) R.string.waking_named else R.string.wake_named, device.label)
}

/** The computers that can start a session, and the ones that can be woken for it. */
@Composable
private fun ComputerPicker(
    account: AccountState,
    chosen: String,
    enabled: Boolean,
    wake: (String) -> Unit,
    choose: (String) -> Unit
) {
    val online = account.computers.firstOrNull { it.deviceId == chosen }
    val label = online?.label
        ?: account.otherDevice(chosen)?.let { stringResource(R.string.computer_offline, it.label) }
        ?: stringResource(R.string.offline)
    val options = buildList {
        if (online == null) add(chosen to label)
        account.computers.forEach { add(it.deviceId to it.label) }
        account.asleep.forEach { add(WAKE + it.deviceId to wakeName(account, it)) }
    }
    MenuPicker(
        stringResource(R.string.computer),
        label,
        options,
        leading = { IconTile(computerSymbol(account.power[chosen]?.system), TileTint.graphite) },
        enabled = enabled
    ) { picked ->
        val sleeper = picked.removePrefix(WAKE)
        when {
            sleeper == picked -> choose(picked)
            account.power[sleeper]?.waking != true -> wake(sleeper)
        }
    }
}

@Composable
private fun FolderStep(
    launcher: Launcher,
    recent: Boolean,
    selected: String?,
    loading: Loading<Unit>,
    browse: () -> Unit,
    choose: (String) -> Unit
) {
    val state by launcher.state.collectAsStateWithLifecycle()
    val places = state.folders
    val failure = loading.failure
    when {
        places != null -> FolderChoices(places, recent, selected, browse, launcher::folders, choose)

        failure != null -> ErrorNote(failure, Modifier.padding(20.dp)) {
            KodosiTextButton(stringResource(R.string.try_again), onClick = loading::again)
        }

        else -> ProgressCaption(stringResource(R.string.loading), Modifier.padding(20.dp))
    }
}

@Composable
private fun ProgramStep(
    model: AppModel,
    draft: NewSession,
    launcher: Launcher,
    loading: Loading<Unit>,
    work: Work,
    short: Boolean,
    openFolders: () -> Unit,
    computer: @Composable () -> Unit,
    started: (String) -> Unit
) {
    val state by launcher.state.collectAsStateWithLifecycle()
    val sessions by model.sessions.state.collectAsStateWithLifecycle()
    val programs = state.agents.filter { it.chat || !draft.chatOnly }
    val agent = state.agent?.takeIf { it in programs }
    val picker = rememberAgentModels(launcher, state.agent?.agent)
    val folder = launchFolder(model, draft, launcher)
    val focus = LocalFocusManager.current
    val failure = work.failure ?: loading.failure
    val start: @Composable (Modifier) -> Unit = { modifier ->
        KodosiButton(
            when {
                work.busy -> stringResource(R.string.working)
                agent != null -> stringResource(R.string.start_agent, agentLabel(agent.kind))
                draft.chatOnly -> stringResource(R.string.new_session)
                else -> stringResource(R.string.open_terminal)
            },
            onClick = {
                focus.clearFocus()
                work.start {
                    launcher.start(agent, folder, draft.prompt.text.toString(), draft.project, draft.chatOnly)?.let {
                        model.preferences.launched(launcher.computer, folder)
                        started(it)
                    }
                }
            },
            enabled = !work.busy && state.loaded &&
                (if (agent == null) !draft.chatOnly else picker.catalog != null),
            size = ButtonSize.LARGE,
            modifier = modifier
        )
    }
    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.Bottom) {
        LazyColumn(
            (if (short) Modifier.height(0.dp) else Modifier.weight(1f)).fillMaxWidth().padding(horizontal = 20.dp),
            verticalArrangement = Arrangement.spacedBy(18.dp)
        ) {
            item {
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    if (!draft.chatOnly) {
                        ProgramChoice(AgentKind.SHELL, state.agent == null, enabled = state.loaded && !work.busy) {
                            model.act { launcher.chooseAgent(null) }
                        }
                    }
                    programs.forEach { entry ->
                        ProgramChoice(entry.kind, entry == state.agent, enabled = !work.busy) {
                            model.act { launcher.chooseAgent(entry.agent) }
                        }
                    }
                }
            }
            if (failure == null) {
                if (!state.loaded || (agent != null && picker.loading)) {
                    item { ProgressCaption(stringResource(R.string.loading)) }
                } else if (draft.chatOnly && programs.isEmpty()) {
                    item { ErrorNote(stringResource(R.string.no_chat_agents)) }
                }
            }
            item {
                ListGroup {
                    computer()
                    ListButton(onClick = {
                        focus.clearFocus()
                        openFolders()
                    }, enabled = !work.busy) {
                        ListLine(
                            stringResource(R.string.folder),
                            subtitle = folder?.let { state.folders?.shown(it) ?: it } ?: "~",
                            leading = { IconTile(AppSymbol.FOLDER, TileTint.teal) }
                        ) { RowArrow() }
                    }
                    ProjectRow(model.projects, draft.project, !work.busy) { draft.project = it }
                    if (agent != null) {
                        AgentOptions(model, launcher, state, agent, picker, !work.busy, draft.chatOnly)
                    }
                }
            }
            (failure ?: picker.failure)?.let { error ->
                item {
                    Column {
                        ErrorNote(error)
                        KodosiTextButton(stringResource(R.string.try_again)) {
                            work.forgetFailure()
                            if (failure == null) picker.retry() else loading.again()
                        }
                    }
                }
            }
        }
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = if (short) 4.dp else 12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            val hasPrompt = agent != null && !draft.chatOnly
            if (hasPrompt) {
                val known = sessions.sessions.firstOrNull { it.hostDeviceId == launcher.computer }
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    val look = shownLook(known?.look ?: TerminalLook.DARK)
                    FirstPrompt(draft.prompt, !work.busy, look, Modifier.weight(2f))
                    if (short) start(Modifier.weight(1f))
                }
            }
            if (!hasPrompt || !short) start(Modifier.fillMaxWidth())
        }
    }
}

@Composable
private fun ProjectRow(store: ProjectStore, selected: String?, enabled: Boolean, choose: (String?) -> Unit) {
    val state by store.state.collectAsStateWithLifecycle()
    if (state.projects.isEmpty() && selected == null) return
    val noProject = stringResource(R.string.no_project)
    val name = selected?.let { store.project(it)?.name ?: stringResource(R.string.project_unavailable) } ?: noProject
    val options = buildList {
        add("" to noProject)
        state.projects.forEach { add(it.id to it.name) }
        if (selected != null && none { it.first == selected }) add(selected to name)
    }
    MenuPicker(
        stringResource(R.string.project),
        name,
        options,
        leading = { IconTile(AppSymbol.PROJECTS, TileTint.blue) },
        enabled = enabled
    ) { choose(it.ifEmpty { null }) }
}

@Composable
private fun ProgramChoice(kind: AgentKind, selected: Boolean, enabled: Boolean, choose: () -> Unit) {
    ChoicePill(agentLabel(kind), selected, enabled, choose, Modifier.alpha(if (enabled) 1f else 0.5f)) {
        AgentMark(kind, 22.dp)
    }
}

@Composable
private fun FirstPrompt(prompt: TextFieldState, enabled: Boolean, look: TerminalLook, modifier: Modifier) {
    val ground = KodosiTheme.colors
    val compact = compactIme()
    KodosiTheme(dark = look == TerminalLook.DARK) {
        val colors = KodosiTheme.colors
        val label = stringResource(R.string.first_prompt)
        Row(
            modifier.heightIn(min = 48.dp).terminalTile(ground, Radius.lg, look = colors)
                .padding(horizontal = 14.dp, vertical = if (compact) 6.dp else 14.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = if (compact) Alignment.CenterVertically else Alignment.Top
        ) {
            Text("\u276f", style = KodosiType.mono, color = colors.accent)
            BasicTextField(
                prompt,
                enabled = enabled,
                lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = if (compact) 2 else 6),
                textStyle = KodosiType.mono.copy(color = colors.ink),
                cursorBrush = SolidColor(colors.accent),
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
                modifier = Modifier.weight(1f).semantics { contentDescription = label },
                decorator = { input ->
                    Box {
                        if (prompt.text.isEmpty()) {
                            Text(
                                stringResource(R.string.type_task),
                                style = KodosiType.mono,
                                color = colors.inkFaint
                            )
                        }
                        input()
                    }
                }
            )
        }
    }
}

@Composable
private fun AgentOptions(
    model: AppModel,
    launcher: Launcher,
    state: LauncherState,
    agent: AgentInfo,
    picker: ModelPicker,
    enabled: Boolean,
    chatOnly: Boolean
) {
    val pick = state.choice.pick(agent.agent)
    val permissions = pick.permissions?.takeIf(agent.permissions::contains) ?: agent.defaultPermissions
    fun choose(next: AgentPick) = model.act { launcher.choose(next) }
    if (agent.accounts.size > 1) {
        val account = agent.accounts.indexOfFirst { it.name == pick.account }.coerceAtLeast(0)
        MenuPicker(
            stringResource(R.string.account),
            agent.accounts[account].label,
            agent.accounts.map { it.name to it.label },
            leading = { AgentMark(agent.kind, 28.dp, account = account) },
            enabled = enabled
        ) { choose(pick.copy(account = it)) }
    }
    val settings = pick.settings.copy(permissions = permissions)
    val rows = AgentRows(agent.kind, picker.catalog, settings, waiting = null, enabled) {
        choose(pick.with(it, picker.catalog))
    }
    rows.Model(picker.onOpen)
    rows.Effort()
    rows.ContextWindow()
    if (agent.fast) rows.Fast()
    val chat = agent.chat && (chatOnly || pick.chat)
    if (agent.chat) {
        MenuPicker(
            stringResource(R.string.opens_in),
            stringResource(if (chat) R.string.chat else R.string.terminal),
            listOf("terminal" to stringResource(R.string.terminal), "chat" to stringResource(R.string.chat)),
            leading = { IconTile(if (chat) AppSymbol.CHAT else AppSymbol.TERMINAL, agent.kind.tint()) },
            enabled = enabled && !chatOnly,
            details = mapOf(
                "terminal" to openingDetail(agent.ownChat, chat = false),
                "chat" to openingDetail(agent.ownChat, chat = true)
            )
        ) { choose(pick.copy(chat = it == "chat")) }
    }
    if (agent.permissions.size > 1) rows.Permissions(agent.permissions)
    if (agent.outputs.isNotEmpty() && !(chat && agent.ownChat)) {
        val output = pick.output?.takeIf(agent.outputs::contains) ?: agent.defaultOutput
        MenuPicker(
            stringResource(R.string.agent_output),
            output.label(),
            agent.outputs.map { it.name to it.label() },
            leading = { IconTile(AppSymbol.LIST, TileTint.blue) },
            enabled = enabled,
            details = agent.outputs.associate { it.name to it.detail() }
        ) { choose(pick.copy(output = AgentOutput.valueOf(it))) }
    }
    if (state.readingUsage && state.usage == null && agent.reportsUsage && agent.accounts.any { it.identity != null }) {
        ProgressCaption(stringResource(R.string.reading_usage), Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
    }
    state.usage.orEmpty().filter { it.agent == agent.agent }.forEach { usage ->
        usage.limits.forEach { limit ->
            ListLine(usage.account, subtitle = usageWindow(limit.minutes, limit.scope), leading = {
                UsageRing(limit.used / 100f, limit.level, Modifier.size(26.dp), stroke = 2.dp)
            }) { Text(percentWords(limit.used), style = KodosiType.mono, color = limit.level.tint()) }
        }
    }
}

private const val WAKE = "wake:"
