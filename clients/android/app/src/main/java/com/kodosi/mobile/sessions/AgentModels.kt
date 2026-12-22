package com.kodosi.mobile.sessions

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import com.kodosi.mobile.AppModel
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.Serializable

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
    return rememberAgentModels(host?.let(model::launcher), session.agent.name.lowercase(), model.words.didNotWork)
}

@Composable
internal fun rememberAgentModels(
    launcher: Launcher?,
    agent: String?,
    didNotWork: String,
    launching: Boolean = false
): ModelPicker = key(launcher, agent) {
    var catalog by remember { mutableStateOf<AgentModels?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    // Passive discovery must never open a provider sign-in. Only opening the picker may ask.
    var request by remember { mutableStateOf<Boolean?>(false) }
    LaunchedEffect(request) {
        val ask = request ?: return@LaunchedEffect
        if (launcher == null || agent == null) return@LaunchedEffect
        failure = null
        try {
            catalog = launcher.models(agent, ask, launching)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            failure = error.localizedMessage ?: didNotWork
        }
        request = null
    }
    val ask = { request = true }
    ModelPicker(catalog, failure, request != null, { request = false }, ask.takeIf { catalog?.listed == false })
}
