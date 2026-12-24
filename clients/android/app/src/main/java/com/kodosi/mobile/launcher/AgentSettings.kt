package com.kodosi.mobile.launcher

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.WhileResumed
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject

@Serializable
enum class AgentPermissions { ASK, AUTO, UNRESTRICTED }

@Serializable
enum class AgentOutput { QUIET, STANDARD, DETAILED }

@Serializable
data class AgentSettings(
    val model: String? = null,
    val effort: String? = null,
    val context: String? = null,
    val permissions: AgentPermissions? = null,
    val output: AgentOutput? = null,
    val fast: Boolean? = null
) {
    /** Only what was chosen. */
    fun fields(): JsonObject = JsonObject(
        fields(
            "model" to model,
            "effort" to effort,
            "context" to context,
            "permissions" to permissions,
            "output" to output,
            "fast" to fast
        ).filterValues { it != JsonNull }
    )

    fun applying(pending: AgentSettings): AgentSettings {
        val sameModel = pending.model == null
        return AgentSettings(
            model = pending.model ?: model,
            effort = pending.effort ?: effort.takeIf { sameModel },
            context = pending.context ?: context.takeIf { sameModel },
            permissions = pending.permissions ?: permissions,
            output = pending.output ?: output,
            fast = pending.fast ?: fast
        )
    }
}

@Serializable
data class AgentLive(
    val model: Boolean,
    val effort: Boolean,
    val context: Boolean,
    val fast: Boolean,
    val permissions: List<AgentPermissions>,
    val keeps: Boolean
)

@Serializable
data class ModelContext(val id: String, val label: String, val costsMore: Boolean = false)

@Serializable
data class AgentModel(
    val id: String,
    val label: String,
    val efforts: List<String> = emptyList(),
    val contexts: List<ModelContext> = emptyList()
)

@Serializable
data class AgentModels(val models: List<AgentModel>, private val efforts: List<String>) {
    fun label(id: String?): String? = models.firstOrNull { it.id == id }?.label ?: id

    fun levels(id: String?): List<String> = models.firstOrNull { it.id == id }?.efforts ?: efforts

    fun contexts(id: String?): List<ModelContext> = models.firstOrNull { it.id == id }?.contexts.orEmpty()
}

/** The models that a person can pick. */
internal class ModelPicker(val catalog: AgentModels?, val loading: Boolean, val onOpen: (() -> Unit)?)

/** The models of the agent of a session, unless it is on somebody else's computer. */
@Composable
internal fun rememberAgentModels(model: AppModel, session: RuntimeSession, load: Boolean): ModelPicker {
    val host = session.hostDeviceId?.takeIf { load && session.isOwner } ?: return ModelPicker(null, false, null)
    val launcher = model.launcher(host)
    val agent = session.agent.name.lowercase()
    WhileResumed(launcher, agent) { launcher.look(models = agent) }
    val state by launcher.state.collectAsStateWithLifecycle()
    return state.allAgents.firstOrNull { it.agent == agent }.picker(model, launcher)
}

/** Asking can open the agent's own sign-in, so only the open picker does. */
internal fun AgentInfo?.picker(model: AppModel, launcher: Launcher): ModelPicker = ModelPicker(
    this?.models,
    this?.modelsPending == true,
    onOpen = this?.takeIf { it.installed && it.models == null && !it.modelsPending }
        ?.let { info -> { model.act { launcher.askModels(info.agent) } } }
)
