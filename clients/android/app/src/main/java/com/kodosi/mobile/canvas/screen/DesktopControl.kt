package com.kodosi.mobile.canvas.screen

import com.kodosi.mobile.canvas.CanvasStore
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.sessions.RuntimeSession
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement

/** What an agent or a person does with a window, as the engine tells the owner of the session. */
@Serializable
data class DesktopState(
    val phase: Phase,
    val generation: Long,
    val revision: Long?,
    val run: String?,
    val window: String?,
    val mine: Boolean,
    val inputGeneration: Long?,
    val canResume: Boolean,
    val watching: List<String>,
    val driver: String?,
    val watchable: Boolean,
    /** A person at another device can look at the window now. */
    val canWatch: Boolean,
    val result: String?,
    val computer: Computer? = null,
    val decisions: Boolean = false,
    val controls: List<Control> = emptyList(),
    val target: String? = null,
    val choice: String? = null,
    /** How it reads. Null when there is only to say who controls the window. */
    val words: String? = null
) {
    @Serializable
    enum class Phase { IDLE, STARTING, AGENT, PAUSING, HUMAN, LIVE, PAUSED, STOPPING }

    @Serializable
    data class Computer(val device: String, val name: String)

    @Serializable
    data class Control(val reference: String, val label: String, val kind: String)

    @Serializable
    data class Marker(
        val x: Float,
        val y: Float,
        val width: Float,
        val height: Float,
        val action: Action,
        val step: Int,
        val note: String?,
        val verified: Boolean
    ) {
        @Serializable
        enum class Action { INSPECT, POINT, CLICK, SET, TYPE, PRESS, SCROLL, DRAG, WAIT }
    }
}

internal class LiveTurn(val run: String, val generation: Long, val device: String?) {
    fun owns(state: DesktopState?): Boolean = state != null && state.run == run && state.generation == generation &&
        state.computer?.device == device && state.phase == DesktopState.Phase.LIVE && state.mine
}

/** What the person does with the window of a session: looks at it, takes it over, gives it back. */
internal class DesktopControl(
    private val canvas: CanvasStore,
    private var entry: RuntimeSession,
    private val scope: CoroutineScope
) {
    val incarnation = entry.incarnationId

    /** The window, as long as it is in use. */
    val state = MutableStateFlow(entry.window)
    val watching = MutableStateFlow(false)
    val takeover = MutableStateFlow<LiveTurn?>(null)
    val changing = MutableStateFlow(false)
    val failure = MutableStateFlow<String?>(null)
    val decisions = MutableStateFlow(false)

    /** How often somebody at the computer used the window in between. */
    val touches = MutableStateFlow(0)
    private val account = canvas.account
    private var closed = false
    private var step: Job? = null

    /** The person waits for a takeover. */
    private var starting = false
    private val available get() = !closed && canvas.account == account

    fun observe(session: RuntimeSession) {
        val changed = session.program != entry.program || session.programAccount != entry.programAccount ||
            session.hostDeviceId != entry.hostDeviceId || session.ownerUserId != entry.ownerUserId
        entry = session
        if (changed) {
            decisions.value = false
            endTakeover()
        }
        session.window?.let { if (it != state.value) accept(it) }
    }

    private fun accept(next: DesktopState) {
        val previous = state.value
        if (takeover.value?.owns(next) == false) takeover.value = null
        if (next.result == "interrupted" && next.revision != previous?.revision) touches.value++
        if (previous?.run != next.run || previous?.computer?.device != next.computer?.device || !next.canWatch) {
            watching.value = false
        }
        state.value = next
        if (takeover.value != null && !next.watchable) endTakeover()
    }

    /** The window went, or the session did. A takeover that was asked for has no answer yet then. */
    fun close(ended: Boolean = false) {
        if (ended && available && starting) canvas.reportTakeoverFailure()
        closed = true
        starting = false
        step?.cancel()
        changing.value = false
        decisions.value = false
        takeover.value = null
        watching.value = false
        state.value = null
        failure.value = null
    }

    private suspend fun ask(intent: JsonObject): DesktopState {
        if (!available) throw CancellationException()
        val reply = canvas.ask(entry.id, fields("type" to "desktop", "intent" to intent))
        if (!available) throw CancellationException()
        return RuntimeJson.decodeFromJsonElement(checkNotNull(reply["state"]))
    }

    fun watch() {
        watching.value = available && state.value?.canWatch == true
    }

    fun stop() {
        takeover.value = null
        watching.value = false
        val run = state.value?.run ?: return
        request(fields("do" to "stop", "run" to run))
    }

    fun hide() {
        watching.value = false
        endTakeover()
    }

    fun resume() {
        val current = state.value ?: return
        if (!current.canResume || changing.value) return
        takeover.value = null
        request(fields("do" to "resume", "run" to current.run, "generation" to current.generation))
    }

    suspend fun checkDecisions() {
        if (!available || takeover.value != null) return
        decisions.value = try {
            ask(fields("do" to "liveReady")).decisions
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            false
        }
    }

    fun startTakeover(source: DesktopState) {
        val current = state.value ?: return
        if (!decisions.value || changing.value || !watching.value || !current.canWatch ||
            current.inputGeneration == null ||
            current.phase == DesktopState.Phase.LIVE || current.run != source.run ||
            current.generation != source.generation ||
            current.computer?.device != source.computer?.device
        ) {
            return
        }
        request(fields("do" to "liveStart", "run" to source.run, "generation" to source.generation)) { next ->
            val waited = starting
            starting = false
            val grant = LiveTurn(requireNotNull(current.run), current.generation + 1, current.computer?.device)
            if (!grant.owns(next) || !grant.owns(state.value)) {
                if (waited) {
                    if (next.run == null || next.phase == DesktopState.Phase.STOPPING) {
                        canvas.reportTakeoverFailure()
                    } else {
                        failure.value = canvas.takeoverFailed
                    }
                }
                return@request
            }
            if (!waited || !watching.value || state.value?.watchable != true) return@request stop()
            takeover.value = grant
        }
        starting = true
    }

    fun endTakeover() {
        starting = false
        val active = takeover.value ?: return
        takeover.value = null
        if (active.owns(state.value)) stop()
    }

    fun closeTakeover() {
        if (state.value?.canResume == true) resume() else stop()
    }

    fun canDirect(grant: LiveTurn) = available && takeover.value === grant && grant.owns(state.value) &&
        watching.value && state.value?.watchable == true

    suspend fun liveRequest(grant: LiveTurn, action: String, vararg extra: Pair<String, Any?>): DesktopState {
        if (!canDirect(grant)) throw CancellationException()
        val answer = ask(fields("do" to action, "run" to grant.run, "generation" to grant.generation, *extra))
        if (!canDirect(grant)) throw CancellationException()
        if (!grant.owns(answer)) {
            takeover.value = null
            throw CancellationException()
        }
        if (!answer.watchable) {
            endTakeover()
            throw CancellationException()
        }
        return answer
    }

    /** One step of the person at a time. What it changes comes with the session before the answer. */
    private fun request(intent: JsonObject, after: (DesktopState) -> Unit = {}) {
        if (!available) return
        step?.cancel()
        starting = false
        changing.value = true
        step = scope.launch {
            try {
                val answer = ask(intent)
                changing.value = false
                failure.value = null
                after(answer)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (problem: Exception) {
                changing.value = false
                endTakeover()
                failure.value = (problem as? RuntimeFailure)?.message ?: canvas.unavailable
            }
        }
    }
}
