package com.kodosi.mobile.canvas

import com.kodosi.mobile.canvas.files.CanvasFiles
import com.kodosi.mobile.canvas.screen.DesktopControl
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.value
import com.kodosi.mobile.sessions.RuntimeSession
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonObject

/** Asks a session's computer something about its canvas. */
internal suspend fun CommandSink.askCanvas(session: String, request: JsonObject): JsonObject =
    request("canvas.request", fields("sessionId" to session, "request" to request)).value("answer")

class CanvasStore(private val commands: CommandSink, private val words: Words, private val scope: CoroutineScope) {
    /**
     * The runtime's rule for a canvas view (`runtime/src/canvas/view.rs`): a view and an action in, a
     * step out. Tests run without the runtime and replace it.
     */
    var viewStep: (ByteArray, ByteArray) -> ByteArray? = { view, action -> NativeRuntime.canvasStep(view, action) }

    val files = CanvasFiles(commands, words)
    private val desktops = mutableMapOf<String, DesktopControl>()

    /** Each session's canvas view, kept as the runtime gave it, and what it last observed. */
    private val views = mutableMapOf<String, ByteArray>()
    private val observedViews = mutableMapOf<String, Pair<Canvas?, Boolean>>()
    private var onScreen: String? = null
    val drawn: StateFlow<Map<String, CanvasDrawn>>
        field = MutableStateFlow<Map<String, CanvasDrawn>>(emptyMap())

    private val woken = mutableSetOf<String>()
    private var observed: List<RuntimeSession>? = null

    /** What arrived on a session's canvas and waits for the person to open it: the key of the thing. */
    val news: StateFlow<Map<String, String>>
        field = MutableStateFlow<Map<String, String>>(emptyMap())

    fun reset() {
        desktops.values.forEach(DesktopControl::close)
        desktops.clear()
        files.reset()
        views.clear()
        observedViews.clear()
        onScreen = null
        woken.clear()
        observed = null
        drawn.value = emptyMap()
        news.value = emptyMap()
    }

    fun observe(sessions: List<RuntimeSession>) {
        if (sessions == observed) return
        observed = sessions
        val byId = sessions.associateBy { it.id }
        val present = byId.keys
        woken.retainAll(
            sessions.filter {
                it.canvas?.browser?.state == CanvasBrowser.State.ASLEEP
            }.map { it.id }.toSet()
        )
        desktops.entries.removeAll { (id, control) ->
            val session = byId[id]
            val gone = session == null || session.window == null || session.incarnationId != control.incarnation
            if (gone) {
                control.close(
                    ended =
                        session != null && session.hasPrivateDesktop && session.incarnationId == control.incarnation
                )
            } else {
                control.observe(session)
            }
            gone
        }
        for (session in sessions) {
            val now = session.canvas to session.isConnected
            if (observedViews.put(session.id, now) == now) continue
            step(session.id, fields("type" to "observe", "connected" to now.second, "canvas" to now.first?.held))
            val followed = step(
                session.id,
                fields(
                    "type" to "follow",
                    "open" to (session.id == onScreen),
                    "opens" to false
                )
            )
            followed?.string("arrived")?.let { news.value += session.id to it }
        }
        views.keys.retainAll(present)
        observedViews.keys.retainAll(present)
        files.observe(observedViews)
        drawn.value = drawn.value.filterKeys { it in present }
        news.value = news.value.filter { (session, key) -> byId[session]?.canvas?.holds(key) == true }
    }

    /** Takes one action on a session's canvas view and keeps what the rule says to draw. */
    private fun step(session: String, action: JsonObject): JsonObject? {
        val answer = viewStep(views[session] ?: byteArrayOf(), action.toString().encodeToByteArray()) ?: return null
        val step = RuntimeJson.parseToJsonElement(answer.decodeToString()).jsonObject
        views[session] = step.getValue("view").toString().encodeToByteArray()
        val shown = RuntimeJson.decodeFromJsonElement<CanvasDrawn>(step.getValue("drawn"))
        if (drawn.value[session] != shown) drawn.value += session to shown
        return step
    }

    /** The person opens a session's canvas: at one thing when they asked for it and it is there. */
    fun open(session: RuntimeSession, at: String?) {
        val action = if (at != null && session.canvas?.holds(at) == true) {
            fields("type" to "reveal", "key" to at)
        } else {
            fields("type" to "open")
        }
        step(session.id, action)
        // The host can reply before the destination is first composed.
        watch(session.id)
    }

    /** The canvas of this session is on screen, so what the host shows there comes to the front. */
    fun watch(session: String) {
        onScreen = session
        news.value -= session
    }

    /** The notice of what arrived has been up long enough. What arrived stays new until the person looks. */
    fun told(session: String) {
        news.value -= session
    }

    /** The person leaves the canvas or sends its notice away. Only a show brings it back, not a change. */
    fun shut(session: String) {
        if (onScreen == session) onScreen = null
        step(session, fields("type" to "shut"))
        news.value -= session
    }

    fun pick(session: String, key: String) {
        step(session, fields("type" to "pick", "key" to key))
    }

    fun reveal(session: String, key: String) {
        step(session, fields("type" to "reveal", "key" to key))
    }

    fun show(session: String, part: CanvasPart) {
        step(session, fields("type" to "show", "kind" to part.key))
    }

    fun saw(session: String, key: String) {
        step(session, fields("type" to "saw", "key" to key))
    }

    fun shelf(session: String, shown: Boolean) {
        step(session, fields("type" to "shelf", "shown" to shown))
    }

    /** Whether the marks on the thing in front open by themselves. [typing] says that the person writes in it now. */
    fun look(session: String, typing: Boolean): Boolean =
        step(session, fields("type" to "look", "typing" to typing))?.flag("marks") == true

    fun putAwayMarks(session: String, key: String, drawn: Boolean) {
        step(session, fields("type" to "putAway", "key" to key, "drawn" to drawn))
    }

    /** Asks the host for a browser or a screen the canvas does not have yet. The canvas shows it once it is there. */
    suspend fun start(session: String, part: CanvasPart) {
        step(session, fields("type" to "expect", "kind" to part.key))
        try {
            if (part == CanvasPart.BROWSER) wake(session) else ask(session, fields("type" to "showScreen"))
        } catch (failure: Exception) {
            step(session, fields("type" to "expect", "kind" to null))
            throw failure
        }
    }

    internal val unavailable get() = words.unavailable
    internal val takeoverFailed get() = words.takeoverFailed
    internal fun reportTakeoverFailure() = commands.onFailure(takeoverFailed)

    internal val account get() = commands.accountUserId to commands.accountEpoch

    internal fun desktop(session: RuntimeSession): DesktopControl {
        val current = desktops[session.id]
        if (current?.incarnation == session.incarnationId) return current
        current?.close()
        return DesktopControl(this, session, scope).also { desktops[session.id] = it }
    }

    suspend fun ask(session: String, request: JsonObject): JsonObject = commands.askCanvas(session, request)

    suspend fun attach(session: String, path: String, page: Boolean = false): String? = commands.request(
        "canvas.attach",
        fields("sessionId" to session, "path" to path, "page" to page)
    ).value<JsonObject>("answer").string("key")

    /** Puts a file of the session's computer on the canvas, in front, as a link names it. Gives its key there. */
    suspend fun showFile(session: String, link: String): String? =
        ask(session, fields("type" to "show", "link" to link)).string("key")?.also { reveal(session, it) }

    suspend fun remove(session: String, key: String) {
        ask(session, fields("type" to "remove", "keys" to listOf(key)))
        files.forget(session, key)
    }

    suspend fun removeAll(session: String) {
        ask(session, fields("type" to "remove", "keys" to emptyList<String>()))
        files.forget(session)
    }

    suspend fun trash(session: String, key: String) {
        ask(session, fields("type" to "trash", "key" to key))
        files.forget(session, key)
    }

    suspend fun wake(session: String) {
        ask(session, fields("type" to "act", "action" to fields("do" to "wake")))
    }

    suspend fun wakeOnce(session: String) {
        if (!woken.add(session)) return
        try {
            wake(session)
        } catch (failure: Exception) {
            woken -= session
            throw failure
        }
    }
}
