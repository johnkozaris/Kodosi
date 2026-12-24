package com.kodosi.mobile.canvas

import com.kodosi.mobile.canvas.screen.DesktopControl
import com.kodosi.mobile.canvas.screen.hasDesktopRun
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.value
import com.kodosi.mobile.sessions.RuntimeSession
import java.util.Base64
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonObject

class CanvasStore(private val commands: CommandSink, private val words: Words, private val scope: CoroutineScope) {
    private data class FileKey(val session: String, val key: String, val preview: Boolean)
    private data class Cached(val revision: Long, val bytes: ByteArray)

    /**
     * The runtime's rule for a canvas view (`runtime/src/canvas/view.rs`): a view and an action in, a
     * step out. Tests run without the runtime and replace it.
     */
    var viewStep: (ByteArray, ByteArray) -> ByteArray? = { view, action -> NativeRuntime.canvasStep(view, action) }

    private val cache = LinkedHashMap<FileKey, Cached>(16, 0.75f, true)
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
    private var generation = 0

    fun reset() {
        generation++
        desktops.values.forEach(DesktopControl::close)
        desktops.clear()
        cache.clear()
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
        woken.retainAll(sessions.filter { it.canvas?.browser?.state == "asleep" }.map { it.id }.toSet())
        desktops.entries.removeAll { (id, control) ->
            val session = byId[id]
            val gone = session == null || !session.hasDesktopRun || session.incarnationId != control.incarnation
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
        cache.entries.removeAll { !keeps(it.key, it.value.revision) }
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

    fun show(session: String, kind: String) {
        step(session, fields("type" to "show", "kind" to kind))
    }

    fun saw(session: String, key: String) {
        step(session, fields("type" to "saw", "key" to key))
    }

    fun shelf(session: String, shown: Boolean) {
        step(session, fields("type" to "shelf", "shown" to shown))
    }

    /** Asks the host for a browser or a screen the canvas does not have yet. The canvas shows it once it is there. */
    suspend fun start(session: String, kind: String) {
        step(session, fields("type" to "expect", "kind" to kind))
        try {
            if (kind == "browser") wake(session) else ask(session, fields("type" to "showScreen"))
        } catch (failure: Exception) {
            step(session, fields("type" to "expect", "kind" to null))
            throw failure
        }
    }

    fun renewDesktops() {
        desktops.values.forEach(DesktopControl::renew)
    }

    internal val unavailable get() = words.unavailable
    internal val takeoverFailed get() = words.takeoverFailed
    internal fun reportTakeoverFailure() = commands.onFailure(takeoverFailed)

    internal val account get() = commands.accountUserId to commands.accountEpoch

    internal fun desktop(session: RuntimeSession): DesktopControl {
        val current = desktops[session.id]
        if (current?.incarnation == session.incarnationId) return current
        current?.close()
        return DesktopControl(this, session, scope).also {
            desktops[session.id] = it
            it.observe(session)
        }
    }

    suspend fun ask(session: String, request: JsonObject): JsonObject =
        commands.request("canvas.request", fields("sessionId" to session, "request" to request)).value("answer")

    fun trim() = cache.clear()

    fun stored(session: String, item: CanvasItem): ByteArray? =
        cache[FileKey(session, item.key, item.hasPreview)]?.takeIf { it.revision == item.revision }?.bytes

    suspend fun source(session: String, item: CanvasItem): ByteArray =
        fetch(FileKey(session, item.key, false), item.revision)

    suspend fun content(session: String, item: CanvasItem): ByteArray =
        fetch(FileKey(session, item.key, item.hasPreview), item.revision)

    private suspend fun fetch(key: FileKey, requested: Long): ByteArray {
        cache[key]?.takeIf { it.revision == requested }?.let { return it.bytes }
        val epoch = generation
        var revision = requested
        repeat(4) {
            var result: ByteArray? = null
            var offset = 0
            while (true) {
                val answer = ask(
                    key.session,
                    fields(
                        "type" to "read",
                        "key" to key.key,
                        "preview" to key.preview,
                        "revision" to revision,
                        "offset" to offset
                    )
                )
                if (epoch != generation) throw RuntimeFailure(words.accountChanged)
                if (answer.string("answer") == "stale") {
                    revision = answer.number("revision") ?: throw RuntimeFailure(words.didNotWork)
                    break
                }
                val size = answer.number("total") ?: throw RuntimeFailure(words.didNotWork)
                val part = answer.string("data")?.let { runCatching { Base64.getDecoder().decode(it) }.getOrNull() }
                    ?: throw RuntimeFailure(words.didNotWork)
                if (answer.string("answer") != "part" || answer.string("key") != key.key ||
                    answer.number("revision") != revision || answer.number("offset") != offset.toLong() ||
                    size !in 0..MAX_FILE_BYTES.toLong() || offset + part.size > size ||
                    (part.isEmpty() && size != 0L) || (result != null && result.size.toLong() != size)
                ) {
                    throw RuntimeFailure(words.didNotWork)
                }
                if (result == null && part.size == size.toInt()) return keep(key, revision, part)
                if (result == null) result = ByteArray(size.toInt())
                part.copyInto(result, offset)
                offset += part.size
                if (offset == result.size) return keep(key, revision, result)
            }
        }
        throw RuntimeFailure(words.didNotWork)
    }

    private fun keeps(key: FileKey, revision: Long): Boolean {
        // The first list and a disconnected computer may not show the files yet.
        val (canvas, connected) = observedViews[key.session] ?: return observed == null
        return !connected || canvas?.availableFile(key.key)?.let { it.revision <= revision } == true
    }

    private fun keep(key: FileKey, revision: Long, bytes: ByteArray): ByteArray {
        if (!keeps(key, revision) || cache[key]?.let { it.revision > revision } == true) return bytes
        cache[key] = Cached(revision, bytes)
        var used = cache.values.sumOf { it.bytes.size.toLong() }
        val oldest = cache.values.iterator()
        while (used > MAX_CACHE_BYTES || cache.size > MAX_CACHE_ENTRIES) {
            used -= oldest.next().bytes.size
            oldest.remove()
        }
        return bytes
    }

    suspend fun attach(session: String, path: String, page: Boolean = false): String? = commands.request(
        "canvas.attach",
        fields("sessionId" to session, "path" to path, "page" to page)
    ).value<JsonObject>("answer").string("key")

    suspend fun remove(session: String, key: String) {
        ask(session, fields("type" to "remove", "keys" to listOf(key)))
        cache.keys.removeAll { it.session == session && it.key == key }
    }

    suspend fun removeAll(session: String) {
        ask(session, fields("type" to "remove", "keys" to emptyList<String>()))
        cache.keys.removeAll { it.session == session }
    }

    suspend fun trash(session: String, key: String) {
        ask(session, fields("type" to "trash", "key" to key))
        cache.keys.removeAll { it.session == session && it.key == key }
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

    private companion object {
        const val MAX_FILE_BYTES = 32 * 1024 * 1024
        const val MAX_CACHE_BYTES = 64 * 1024 * 1024
        const val MAX_CACHE_ENTRIES = 64
    }
}
