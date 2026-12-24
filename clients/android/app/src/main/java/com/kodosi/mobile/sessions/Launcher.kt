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
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

@Serializable
data class AgentAccount(
    val name: String,
    val identity: String? = null,
    val usage: PlanUsage? = null,
    /** Its plan was not read yet. */
    val usagePending: Boolean = false
) {
    val label: String get() = identity ?: name

    /** Its name as a person reads it, without the agent's name in front. Null for the account the agent has by itself. */
    fun title(agent: String): String? {
        if (name == agent) return null
        val own = name.removePrefix(agent)
        val short = own.drop(1).takeIf { own != name && own.length > 1 && own[0] in "-_" } ?: name
        return short.replaceFirstChar(Char::uppercase)
    }
}

@Serializable
data class PlanUsage(val limits: List<UsageLimit>)

@Serializable
data class AgentInfo(
    val agent: String,
    val installed: Boolean,
    val permissions: List<AgentPermissions>,
    val outputs: List<AgentOutput>,
    val defaultPermissions: AgentPermissions,
    val defaultOutput: AgentOutput,
    val accounts: List<AgentAccount> = emptyList(),
    /** More accounts can be added to it on its computer. */
    val addsAccounts: Boolean = false,
    val fast: Boolean = false,
    val chat: Boolean = false,
    val ownChat: Boolean = false,
    /** Null until it said so, and while no page asks. */
    val models: AgentModels? = null,
    /** It is asked for its models now. */
    val modelsPending: Boolean = false,
    /** Its versions, once the computer compared them. */
    val update: AgentUpdate? = null,
    val task: AgentTask? = null
) {
    val kind: AgentKind get() = AgentKind.of(agent)

    /** It is installed or updated now. */
    val setsUp: Boolean get() = task != null && task.failure == null

    val takesUpdate: Boolean get() = !setsUp && update?.updateAvailable == true && update.canUpdate
}

@Serializable
data class AgentUpdate(
    val installedVersion: String? = null,
    val latestVersion: String? = null,
    val updateAvailable: Boolean = false,
    val canUpdate: Boolean = false
)

/** An install or update of an agent. It runs as long as it has no failure. */
@Serializable
data class AgentTask(val kind: Kind, val failure: Failure? = null) {
    enum class Kind { INSTALL, UPDATE }

    /** [command] is what the person can run in a session to see more. */
    @Serializable
    data class Failure(val message: String, val command: String? = null)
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

    /** An empty text takes a choice back. */
    internal fun with(change: AgentSettings): AgentPick = copy(
        model = (change.model ?: model)?.ifEmpty { null },
        effort = (change.effort ?: effort)?.ifEmpty { null },
        context = (change.context ?: context)?.ifEmpty { null },
        permissions = change.permissions ?: permissions,
        output = change.output ?: output,
        fast = change.fast ?: fast
    )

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

data class LauncherState(
    /** What the computer can run. Null until it has said so. */
    private val shown: List<AgentInfo>? = null,
    val choice: AgentChoice = AgentChoice(),
    val checkingUpdates: Boolean = false,
    val folders: FolderList? = null,
    /** Why nothing shows yet. */
    val failure: String? = null
) {
    val loaded: Boolean get() = shown != null

    val allAgents: List<AgentInfo> get() = shown.orEmpty()

    val agents: List<AgentInfo> get() = allAgents.filter { it.installed }

    /** The chosen agent. Null for the shell. */
    val agent: AgentInfo? get() = agents.firstOrNull { it.agent == choice.agent }

    val views: Set<Boolean> get() = agents.filter { it.chat }.map { choice.pick(it.agent).chat }.toSet()

    /** The last answer. The models that no page shows now do not come along. */
    internal fun with(answer: AgentsShown, keepsChoice: Boolean) = copy(
        shown = answer.agents.map { info ->
            info.copy(models = info.models ?: allAgents.firstOrNull { it.agent == info.agent }?.models)
        },
        choice = if (keepsChoice) choice else answer.choice,
        checkingUpdates = answer.checksUpdates,
        failure = null
    )
}

@Serializable
internal data class AgentsShown(
    val revision: Long,
    val agents: List<AgentInfo>,
    val choice: AgentChoice,
    val checksUpdates: Boolean
)

/**
 * The agents of one computer: which there are, how the next session starts, what they offer and used of their plans,
 * and their installs. That computer keeps all of it. The app says what its pages show, and draws the last answer.
 */
class Launcher(private val commands: CommandSink, private val scope: CoroutineScope, val computer: String) {
    val state: StateFlow<LauncherState>
        field = MutableStateFlow(LauncherState())

    /** What a page shows beside which agents there are: the models and the plans of an agent, and newer versions. */
    private class Look(val models: String?, val plan: String?, val updates: Boolean)

    private val looks = mutableListOf<Look>()
    private var following: Job? = null

    /** The choices that are on their way. What the person chose stands until the computer has them all. */
    private var choosing = 0

    private suspend fun request(operation: String, vararg extra: Pair<String, Any?>): RuntimeEvent =
        commands.request(operation, fields("computer" to computer, *extra))

    /** Keeps what a page shows up to date for as long as this runs. */
    suspend fun look(models: String? = null, plan: String? = null, updates: Boolean = false) {
        val look = Look(models, plan, updates)
        looks += look
        following?.cancel()
        following = scope.launch { follow() }
        try {
            awaitCancellation()
        } finally {
            looks -= look
            if (looks.isEmpty()) following?.cancel()
        }
    }

    /** The first answer comes at once, each later one with something new. */
    private suspend fun follow() {
        var seen: Long? = null
        while (true) {
            val wanted = fields(
                "models" to looks.mapNotNull { it.models }.distinct(),
                "plans" to looks.mapNotNull { it.plan }.distinct(),
                "updates" to looks.any { it.updates }
            )
            var answered = false
            val failure = failureOf("") {
                seen = read(wanted, seen) ?: seen
                answered = true
            }
            if (answered) continue
            seen = null
            state.update { if (it.loaded) it else it.copy(failure = failure) }
            delay(2.seconds)
        }
    }

    /** Answers which revision it was, or null when there was nothing new. */
    private suspend fun read(look: JsonObject, after: Long? = null): Long? {
        val answer =
            request("agents.read", "look" to look, "after" to after).value<AgentsShown?>("agents") ?: return null
        state.update { it.with(answer, keepsChoice = choosing > 0) }
        return answer.revision
    }

    /** Asks an agent for its models that says them only on request, because it can open its own sign-in there. */
    suspend fun askModels(agent: String) = quietly { read(fields("models" to listOf(agent), "asked" to true)) }

    suspend fun checkUpdates() = quietly { read(fields("updates" to true, "asked" to true)) }

    /** Installs or updates an agent. The state says how it goes. */
    suspend fun setUp(agent: String, kind: AgentTask.Kind) {
        request("agents.${kind.name.lowercase()}", "agent" to agent)
    }

    /** Shows a choice at once, and keeps it on the computer. */
    private suspend fun choose(change: JsonObject, chosen: (AgentChoice) -> AgentChoice) {
        state.update { it.copy(choice = chosen(it.choice)) }
        choosing++
        try {
            val settled = request("agents.choose", "change" to change).value<AgentChoice>("choice")
            if (choosing == 1) state.update { it.copy(choice = settled) }
        } finally {
            choosing--
        }
    }

    suspend fun chooseAgent(agent: String?) =
        choose(fields("type" to "tab", "agent" to agent)) { it.copy(agent = agent) }

    suspend fun choose(pick: AgentPick) =
        choose(JsonObject(pick.fields() + fields("type" to "pick"))) { it.with(listOf(pick)) }

    suspend fun chooseView(chat: Boolean) = choose(fields("type" to "view", "chat" to chat)) { choice ->
        choice.with(state.value.agents.filter { it.chat }.map { choice.pick(it.agent).copy(chat = chat) })
    }

    suspend fun folders(path: String? = null): FolderList {
        val folders = request("folders.list", "path" to path).value<FolderList>("folders")
        if (path == null) state.update { it.copy(folders = folders) }
        return folders
    }

    suspend fun run(command: String): String? = request("session.create", "command" to command).string("sessionId")

    /** Starts [agent], or the shell without one, as the person chose it. */
    suspend fun start(
        agent: AgentInfo?,
        directory: String?,
        prompt: String?,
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
            "prompt" to prompt?.trim()?.takeIf { it.isNotEmpty() }
        ).string("sessionId")
    }
}
