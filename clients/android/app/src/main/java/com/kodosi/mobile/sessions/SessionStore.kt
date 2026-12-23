package com.kodosi.mobile.sessions

import androidx.compose.foundation.layout.size
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.InvalidEvent
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.value
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.json.JsonElement

data class SessionsState(
    /** All sessions, in the order of the list. The hidden and the closing ones come last. */
    val sessions: List<RuntimeSession> = emptyList(),
    /** The list as a person sees it. */
    val computers: List<SessionComputer> = emptyList(),
    /** No session is missing now. */
    val complete: Boolean = false,
    /** None was missing once, so an empty list means that there is none. */
    val listed: Boolean = false
) {
    /** How many sessions wait for this person. */
    val waiting: Int get() = sessions.count { it.needsYou }

    fun replacementOf(id: String, owner: String?, host: String?): RuntimeSession? {
        if (owner == null || host == null || sessions.any { it.id == id }) return null
        return sessions.singleOrNull {
            it.restoredFrom == id && it.ownerUserId == owner && it.hostDeviceId == host && !it.hidden && it.canOpen
        }
    }
}

data class OpenResult(val failure: String?)

class SessionStore(private val commands: CommandSink) {
    val state: StateFlow<SessionsState>
        field = MutableStateFlow(SessionsState())

    val openResults: StateFlow<Map<String, OpenResult>>
        field = MutableStateFlow(emptyMap())

    private val opening = HashMap<String, Any>()
    internal var watching: String? = null
        private set

    fun session(id: String): RuntimeSession? = state.value.sessions.firstOrNull { it.id == id }

    fun notificationTarget(id: String): RuntimeSession? {
        val listed = state.value.sessions.filterNot { it.hidden }
        return listed.firstOrNull { it.id == id } ?: listed.firstOrNull { it.restoredFrom == id && it.isOwner }
    }

    fun reset() {
        state.value = SessionsState()
        openResults.value = emptyMap()
        opening.clear()
        watching = null
    }

    fun watch(sessionId: String, shown: Boolean) {
        val next = if (shown) sessionId else watching.takeIf { it != sessionId }
        if (next == watching) return
        watching = next
        reportVisible()
    }

    /** The person has the conversation with Dosi before them. */
    var showsDosi = false
        set(value) {
            if (field == value) return
            field = value
            reportVisible()
        }

    fun reportVisible() {
        commands.perform(
            "session.visible",
            fields(
                "sessionIds" to listOfNotNull(watching),
                "dosi" to showsDosi,
                "watching" to (showsDosi || watching != null),
                "onScreen" to true
            )
        )
    }

    suspend fun open(sessionId: String): OpenResult {
        val attempt = Any()
        opening[sessionId] = attempt
        openResults.update { it - sessionId }
        var result = OpenResult(failure = null)
        try {
            commands.request("session.openRemote", fields("sessionId" to sessionId))
        } catch (failure: RuntimeFailure) {
            result = OpenResult(failure.message.orEmpty())
        } finally {
            if (opening[sessionId] === attempt) {
                opening.remove(sessionId)
                openResults.update { it + (sessionId to result) }
            }
        }
        return result
    }

    fun pick(face: SessionFace, sessionId: String) {
        commands.perform("session.face", fields("sessionId" to sessionId, "face" to face))
    }

    fun markUnread(sessionId: String, unread: Boolean) {
        commands.perform("session.unread", fields("sessionId" to sessionId, "unread" to unread))
    }

    fun disconnect(sessionId: String) {
        opening.remove(sessionId)
        openResults.update { it - sessionId }
        commands.perform("session.disconnect", fields("sessionId" to sessionId))
    }

    private fun target(session: RuntimeSession) =
        fields("sessionId" to session.id, "expectedRuntimeIncarnationId" to session.incarnationId)

    fun showChanges(session: RuntimeSession, accepted: () -> Unit) {
        commands.perform("session.changes", target(session), accepted)
    }

    suspend fun attach(session: RuntimeSession, projectId: String?) = act(
        "session.attachProject",
        session,
        fields(
            "projectId" to projectId,
            "expectedProjectId" to session.projectId,
            "expectedUserIds" to session.sharedWith
        )
    )

    suspend fun act(operation: String, session: RuntimeSession, extra: Map<String, JsonElement> = emptyMap()) =
        commands.request(operation, target(session) + extra)

    fun receive(event: RuntimeEvent) {
        if (event.type != "sessions.snapshot") return
        val received = event.value<List<RuntimeSession>>("sessions")
        if (received.distinctBy { it.id }.size != received.size) {
            throw InvalidEvent("a terminal list repeats a terminal")
        }
        val known = state.value.sessions.associateBy(RuntimeSession::id)
        val kept = received.map { session -> known[session.id]?.takeIf { it == session } ?: session }
        val complete = event.value<Boolean>("complete")
        state.update { SessionsState(kept, event.value("computers"), complete, complete || it.listed) }
    }
}
