package com.kodosi.mobile.sessions

import com.kodosi.mobile.chat.UsageLimit
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.failureOf
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.quietly
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.value
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeMark
import kotlin.time.TimeSource
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

@Serializable
data class AgentAccount(val name: String, val identity: String? = null) {
    val label: String get() = identity ?: name
}

@Serializable
data class AgentInfo(
    val agent: String,
    val installed: Boolean,
    val permissions: List<AgentPermissions>,
    val outputs: List<AgentOutput>,
    val defaultPermissions: AgentPermissions,
    val defaultOutput: AgentOutput,
    val accounts: List<AgentAccount> = emptyList(),
    val reportsUsage: Boolean = false,
    val fast: Boolean = false,
    val chat: Boolean = false,
    val ownChat: Boolean = false
) {
    val kind: AgentKind get() = AgentKind.of(agent)
}

/** How a person last started an agent on a computer. Null leaves the choice to the agent. */
@Serializable
data class AgentPick(
    val agent: String,
    val account: String? = null,
    val model: String? = null,
    val effort: String? = null,
    val context: String? = null,
    val permissions: AgentPermissions? = null,
    val output: AgentOutput? = null,
    val fast: Boolean = false,
    val chat: Boolean = true
) {
    val settings: AgentSettings get() = AgentSettings(model, effort, context, permissions, output, fast)

    /** An empty text takes a choice back. Another model keeps only what it offers too. */
    internal fun with(change: AgentSettings, catalog: AgentModels?): AgentPick {
        val model = change.model?.ifEmpty { null }
        val kept = if (change.model == null) {
            this
        } else {
            copy(
                model = model,
                effort = effort?.takeIf { it in catalog?.levels(model).orEmpty() },
                context = context?.takeIf { id -> catalog?.contexts(model).orEmpty().any { it.id == id } }
            )
        }
        return kept.copy(
            effort = (change.effort ?: kept.effort)?.ifEmpty { null },
            context = (change.context ?: kept.context)?.ifEmpty { null },
            permissions = change.permissions ?: permissions,
            output = change.output ?: output,
            fast = change.fast ?: fast
        )
    }

    fun fields(): JsonObject = fields(
        "agent" to agent,
        "account" to account,
        "model" to model,
        "effort" to effort,
        "context" to context,
        "permissions" to permissions,
        "output" to output,
        "fast" to fast,
        "chat" to chat
    )
}

/** What was last chosen on a computer: the agent, or the shell without one, and how each agent starts. */
@Serializable
data class AgentChoice(val agent: String? = null, val picks: List<AgentPick> = emptyList()) {
    fun pick(agent: String): AgentPick = picks.firstOrNull { it.agent == agent } ?: AgentPick(agent)

    fun with(changed: List<AgentPick>): AgentChoice =
        copy(picks = picks.filter { pick -> changed.none { it.agent == pick.agent } } + changed)
}

@Serializable
private data class AgentCatalog(val agents: List<AgentInfo>, val choice: AgentChoice)

@Serializable
data class FolderList(
    val path: String,
    val home: String,
    val parent: String? = null,
    val folders: List<String> = emptyList(),
    val recent: List<String> = emptyList()
) {
    private val separator get() = if (home.contains('\\')) "\\" else "/"

    fun child(name: String): String = path.trimEnd('/', '\\') + separator + name

    fun shown(folder: String): String {
        val start = home.trimEnd('/', '\\') + separator
        return when {
            folder == home -> "~"
            folder.startsWith(start) -> "~" + separator + folder.removePrefix(start)
            else -> folder
        }
    }
}

@Serializable
data class AgentUpdateInfo(
    val agent: String,
    val installedVersion: String? = null,
    val latestVersion: String? = null,
    val updateAvailable: Boolean = false,
    val canUpdate: Boolean = false
)

@Serializable
private data class AgentUpdatesReply(val agents: List<AgentUpdateInfo>)

/** Installs or updates an agent. */
@Serializable
data class AgentTask(
    val agent: String,
    val kind: Kind,
    val status: Status,
    val message: String? = null,
    val command: String? = null
) {
    enum class Kind { INSTALL, UPDATE }

    enum class Status { RUNNING, DONE, FAILED }

    val running: Boolean get() = status == Status.RUNNING

    val failed: Boolean get() = status == Status.FAILED
}

@Serializable
private data class AgentTasksReply(val revision: Long, val tasks: List<AgentTask>)

@Serializable
data class AccountUsage(val agent: String, val account: String, val limits: List<UsageLimit>)

@Serializable
private data class AgentUsageReply(val accounts: List<AccountUsage>)

data class LauncherState(
    /** What the computer can run. Null until it has said so, like the other answers. */
    private val catalog: List<AgentInfo>? = null,
    val choice: AgentChoice = AgentChoice(),
    val folders: FolderList? = null,
    val usage: List<AccountUsage>? = null,
    val readingUsage: Boolean = false,
    val updates: Map<String, AgentUpdateInfo>? = null,
    val checkingUpdates: Boolean = false,
    val served: Map<String, AgentTask> = emptyMap(),
    val refused: Map<String, AgentTask> = emptyMap()
) {
    val loaded: Boolean get() = catalog != null

    val allAgents: List<AgentInfo> get() = catalog.orEmpty()

    val agents: List<AgentInfo> get() = allAgents.filter { it.installed }

    /** The chosen agent. Null for the shell. */
    val agent: AgentInfo? get() = agents.firstOrNull { it.agent == choice.agent }

    /** What the computer does, and what it did not even start. */
    val tasks: Map<String, AgentTask> get() = served + refused.filterKeys { served[it]?.running != true }

    val updatableAgents: List<AgentInfo>
        get() = agents.filter { info ->
            val update = updates?.get(info.agent)
            update?.updateAvailable == true && update.canUpdate && tasks[info.agent]?.running != true
        }

    val views: Set<Boolean> get() = agents.filter { it.chat }.map { choice.pick(it.agent).chat }.toSet()
}

/** What one computer can start, and what was chosen there. */
class Launcher(private val commands: CommandSink, val computer: String) {
    val state: StateFlow<LauncherState>
        field = MutableStateFlow(LauncherState())
    private var changes = 0
    private var listed: TimeMark? = null
    private var tasksRevision: Long? = null
    private val checking = Mutex()

    private suspend fun request(operation: String, vararg extra: Pair<String, Any?>): RuntimeEvent =
        commands.request(operation, fields("computer" to computer, *extra))

    private suspend inline fun <reified T> ask(operation: String, vararg extra: Pair<String, Any?>): T =
        request(operation, *extra).value("result")

    suspend fun agents(force: Boolean = false) {
        if (!force && listed?.let { it.elapsedNow() < RELISTING } == true) return
        val asOf = changes
        val catalog = ask<AgentCatalog>("provider.agents")
        state.update { it.copy(catalog = catalog.agents, choice = if (asOf == changes) catalog.choice else it.choice) }
        listed = TimeSource.Monotonic.markNow()
    }

    internal suspend fun models(agent: String, ask: Boolean): AgentModels {
        val asOf = changes
        return ask<AgentModels>("provider.agentModels", "agent" to agent, "ask" to ask).also { adopt(it.choice, asOf) }
    }

    /** Shows a choice at once, and keeps it on the computer. */
    private suspend fun choose(change: JsonObject, chosen: (AgentChoice) -> AgentChoice) {
        val asOf = ++changes
        state.update { it.copy(choice = chosen(it.choice)) }
        adopt(ask<AgentChoice>("provider.choose", "change" to change), asOf)
    }

    suspend fun chooseAgent(agent: String?) =
        choose(fields("type" to "tab", "agent" to agent)) { it.copy(agent = agent) }

    suspend fun choose(pick: AgentPick) =
        choose(JsonObject(pick.fields() + fields("type" to "pick"))) { it.with(listOf(pick)) }

    suspend fun chooseView(chat: Boolean) = choose(fields("type" to "view", "chat" to chat)) { choice ->
        choice.with(state.value.agents.filter { it.chat }.map { choice.pick(it.agent).copy(chat = chat) })
    }

    /** The answer to an older question must not undo a newer choice. */
    private fun adopt(answer: AgentChoice, asOf: Int) {
        if (asOf == changes) state.update { it.copy(choice = it.choice.copy(picks = answer.picks)) }
    }

    suspend fun folders(path: String? = null): FolderList {
        val folders = request("folders.list", "path" to path).value<FolderList>("folders")
        if (path == null) state.update { it.copy(folders = folders) }
        return folders
    }

    suspend fun usage() {
        state.update { it.copy(readingUsage = true) }
        try {
            val usage = ask<AgentUsageReply>("provider.usage").accounts
            state.update { it.copy(usage = usage) }
        } finally {
            state.update { it.copy(readingUsage = false) }
        }
    }

    suspend fun checkUpdates(force: Boolean = false) = checking.withLock {
        state.update { it.copy(checkingUpdates = true) }
        try {
            quietly {
                val updates = ask<AgentUpdatesReply>("provider.agentUpdates", "force" to force).agents
                state.update { it.copy(updates = updates.associateBy(AgentUpdateInfo::agent)) }
                if (force) agents(force = true)
            }
        } finally {
            state.update { it.copy(checkingUpdates = false) }
        }
    }

    suspend fun updateAllAgents() {
        state.value.updatableAgents.forEach { startTask(it.agent, AgentTask.Kind.UPDATE) }
    }

    /** Installs or updates an agent. The state says how it goes. */
    suspend fun startTask(agent: String, kind: AgentTask.Kind) {
        state.update { it.copy(refused = it.refused - agent) }
        val askedAt = tasksRevision
        val refusal = failureOf("") {
            adopt(ask<AgentTasksReply>("provider.${kind.name.lowercase()}Agent", "agent" to agent), askedAt)
        } ?: return
        val refused = AgentTask(agent, kind, AgentTask.Status.FAILED, refusal)
        state.update { it.copy(refused = it.refused + (agent to refused)) }
    }

    /** The first question is answered at once, each later one when something changed. */
    suspend fun watchTasks() {
        var after: Long? = null
        while (true) {
            val askedAt = tasksRevision
            val failure = failureOf("") {
                adopt(ask<AgentTasksReply>("provider.agentTasks", "after" to after), askedAt)
                after = tasksRevision
            }
            if (failure != null) delay(2.seconds)
        }
    }

    private suspend fun adopt(reply: AgentTasksReply, askedAt: Long?) {
        val known = tasksRevision
        // A computer that restarted counts from the start again. An answer that a newer one overtook is worth nothing.
        if (known != null && known != askedAt && (reply.revision < known || (askedAt ?: 0) > known)) return
        tasksRevision = reply.revision
        val before = state.value.served
        val served = reply.tasks.associateBy(AgentTask::agent)
        state.update { state ->
            state.copy(
                served = served,
                refused = state.refused.filterKeys {
                    served[it] == null || served[it] == before[it]
                }
            )
        }
        if (before.values.any { it.running && served[it.agent]?.status == AgentTask.Status.DONE }) {
            quietly { agents(force = true) }
            checkUpdates(force = true)
        }
    }

    suspend fun run(command: String): String? = request("session.create", "command" to command).string("sessionId")

    /** Starts [agent], or the shell without one, as the person chose it. */
    suspend fun start(
        agent: AgentInfo?,
        directory: String?,
        prompt: String,
        project: String?,
        chatOnly: Boolean
    ): String? {
        val pick = agent?.let { state.value.choice.pick(it.agent) }
        // A provider can defer listing its models. Empty IDs would clear the saved selection.
        val plan = pick?.copy(
            model = pick.model.orEmpty(),
            effort = pick.effort.orEmpty(),
            context = pick.context.orEmpty(),
            output = pick.output.takeIf { agent.outputs.isNotEmpty() },
            chat = agent.chat && (chatOnly || pick.chat)
        )
        return request(
            "session.create",
            "workingDir" to directory,
            "projectId" to project,
            "agent" to plan?.fields(),
            "prompt" to prompt.trim().takeIf { !chatOnly && plan != null && it.isNotEmpty() }
        ).string("sessionId")
    }
}

private val RELISTING = 8.seconds
