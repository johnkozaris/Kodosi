package com.kodosi.mobile.sessions

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.rememberLoading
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
internal class AgentModels(
    val models: List<AgentModel>,
    private val efforts: List<Effort>,
    val listed: Boolean,
    val choice: AgentChoice
) {
    @Serializable
    internal class Effort(val id: String)

    fun label(id: String?): String? = models.firstOrNull { it.id == id }?.label ?: id

    fun levels(id: String?): List<String> {
        val allowed = models.firstOrNull { it.id == id }?.efforts
        return efforts.mapNotNull { effort -> effort.id.takeIf { allowed == null || it in allowed } }
    }

    fun contexts(id: String?): List<ModelContext> = models.firstOrNull { it.id == id }?.contexts.orEmpty()
}

/** The models that a person can pick, and how asking for them goes. */
internal class ModelPicker(
    val catalog: AgentModels?,
    val failure: String?,
    val loading: Boolean,
    val retry: () -> Unit,
    val onOpen: (() -> Unit)?
)

@Composable
internal fun rememberAgentModels(model: AppModel, session: RuntimeSession, load: Boolean): ModelPicker {
    val host = session.hostDeviceId?.takeIf { load && session.isOwner }
    return rememberAgentModels(host?.let(model::launcher), session.agent.name.lowercase())
}

@Composable
internal fun rememberAgentModels(launcher: Launcher?, agent: String?): ModelPicker = key(launcher, agent) {
    if (launcher == null || agent == null) ModelPicker(null, null, false, {}, null) else modelsOf(launcher, agent)
}

@Composable
private fun modelsOf(launcher: Launcher, agent: String): ModelPicker {
    // Asking may open the agent's own sign-in, so only the open picker does. What loads by itself never asks.
    var ask by remember { mutableStateOf(false) }
    val models = rememberLoading(ask) { launcher.models(agent, ask) }
    return ModelPicker(
        models.value,
        models.failure,
        models.busy,
        retry = { if (ask) ask = false else models.again() },
        onOpen = { if (ask) models.again() else ask = true }.takeIf { models.value?.listed == false }
    )
}
