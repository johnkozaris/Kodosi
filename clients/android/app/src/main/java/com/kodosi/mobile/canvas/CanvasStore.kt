package com.kodosi.mobile.canvas

import com.kodosi.mobile.chat.ChatPictureCache
import com.kodosi.mobile.chat.SessionChat
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.value
import com.kodosi.mobile.sessions.RuntimeSession
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.Base64
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonObject

class CanvasStore(private val commands: CommandSink, private val words: Words, private val scope: CoroutineScope) {
    private data class Cached(val session: String, val key: String, val revision: Long)

    /**
     * The runtime's rule for a canvas view (`runtime/src/canvas/view.rs`): a view and an action in, a
     * step out. Tests run without the runtime and replace it.
     */
    var viewStep: (ByteArray, ByteArray) -> ByteArray? = { view, action -> NativeRuntime.canvasStep(view, action) }

    private val cache = LinkedHashMap<Cached, ByteArray>(16, 0.75f, true)
    private val links = mutableSetOf<DocumentLink>()
    private val chats = mutableMapOf<String, SessionChat>()
    private val desktops = mutableMapOf<String, DesktopControl>()

    /** Each session's canvas view, kept as the runtime gave it, and what it last observed. */
    private val views = mutableMapOf<String, ByteArray>()
    private val observedViews = mutableMapOf<String, JsonObject>()
    private var onScreen: String? = null
    val drawn: StateFlow<Map<String, CanvasDrawn>>
        field = MutableStateFlow<Map<String, CanvasDrawn>>(emptyMap())
    internal val pictures = ChatPictureCache()
    private val pictureRequests = Semaphore(PICTURE_REQUESTS)

    private val woken = mutableSetOf<String>()
    private var observed: List<RuntimeSession>? = null

    /** What arrived on a session's canvas and waits for the person to open it: the key of the thing. */
    val news: StateFlow<Map<String, String>>
        field = MutableStateFlow<Map<String, String>>(emptyMap())
    private var generation = 0

    var unreadableChatFrame: (String) -> Unit = {}

    fun reset() {
        generation++
        chats.values.forEach(SessionChat::close)
        chats.clear()
        desktops.values.forEach(DesktopControl::close)
        desktops.clear()
        links.toList().forEach(DocumentLink::close)
        cache.clear()
        pictures.clear()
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
        cache.keys.removeAll { it.session !in present }
        woken.retainAll(sessions.filter { it.canvas?.browser?.state == "asleep" }.map { it.id }.toSet())
        chats.entries.removeAll { (session, chat) -> (session !in present).also { gone -> if (gone) chat.close() } }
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
            val action = fields(
                "type" to "observe",
                "connected" to session.isConnected,
                "canvas" to session.canvas?.held
            )
            if (observedViews.put(session.id, action) == action) continue
            step(session.id, action)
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
        news.value -= session.id
    }

    /** The canvas of this session is on screen, so what the host shows there comes to the front. */
    fun watch(session: String) {
        onScreen = session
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

    fun close(session: String, kind: String) {
        step(session, fields("type" to "close", "kind" to kind))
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

    fun receive(event: RuntimeEvent) {
        links.toList().forEach { it.receive(event) }
    }

    fun renewPipes() {
        desktops.values.forEach(DesktopControl::renew)
        links.toList().forEach(DocumentLink::renewAfterLoss)
    }

    fun link(session: String, key: String): DocumentLink = DocumentLink(commands, scope, session, key) {
        links.remove(it)
    }
        .also { links.add(it) }

    internal val unavailable get() = words.unavailable
    internal val takeoverFailed get() = words.takeoverFailed
    internal fun reportTakeoverFailure() = commands.onFailure(takeoverFailed)

    internal val account get() = commands.accountUserId to commands.accountEpoch

    fun chat(session: String): SessionChat =
        chats.getOrPut(session) { SessionChat(this, session, scope) { unreadableChatFrame(it) } }

    internal suspend fun draft(session: String, key: String): JsonObject? =
        commands.request("chat.draft", fields("sessionId" to session, "key" to key))["draft"] as? JsonObject

    internal fun saveDraft(session: String, key: String, text: String, literal: Boolean) {
        commands.send(
            "chat.saveDraft",
            fields("sessionId" to session, "key" to key, "draft" to fields("text" to text, "literal" to literal))
        )
    }

    internal fun releaseIdleHistory() {
        chats.values.forEach(SessionChat::releaseIdleHistory)
    }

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

    suspend fun sendMessage(
        pipe: String,
        destination: String,
        id: String,
        text: String,
        pictures: List<File>,
        files: List<File>,
        promptFor: Pair<String, String>? = null,
        literal: Boolean = false
    ) {
        val payload = buildList<Pair<String, Any?>> {
            add("pipe" to pipe)
            add("destination" to destination)
            add("messageId" to id)
            add("text" to text)
            add("pictures" to pictures.map(File::getAbsolutePath))
            add("files" to files.map(File::getAbsolutePath))
            if (literal) add("literal" to true)
            if (promptFor != null) {
                add("promptFor" to fields("agent" to promptFor.first, "incarnationId" to promptFor.second))
            }
        }
        commands.request("chat.send", fields(*payload.toTypedArray()))
    }

    suspend fun picture(pipe: String, name: String, small: Boolean): File = pictureRequests.withPermit {
        val answer = commands.request("chat.picture", fields("pipe" to pipe, "name" to name, "small" to small))
        File(answer.string("file") ?: throw RuntimeFailure(words.didNotWork))
    }

    fun stored(session: String, item: CanvasItem): ByteArray? = cache[Cached(session, item.key, item.revision)]

    suspend fun content(session: String, item: CanvasItem): ByteArray {
        val cached = Cached(session, item.key, item.revision)
        cache[cached]?.let { return it }
        val epoch = generation
        var revision = item.revision
        repeat(4) {
            val result = ByteArrayOutputStream()
            var total: Long? = null
            while (total == null || result.size().toLong() < total) {
                val answer = ask(
                    session,
                    fields(
                        "type" to "read",
                        "key" to item.key,
                        "revision" to revision,
                        "offset" to result.size()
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
                if (answer.string("answer") != "part" || answer.string("key") != item.key ||
                    answer.number("revision") != revision || answer.number("offset") != result.size().toLong() ||
                    size !in 0..MAX_FILE_BYTES.toLong() || result.size() + part.size > size ||
                    (part.isEmpty() && result.size().toLong() != size) || (total != null && total != size)
                ) {
                    throw RuntimeFailure(words.didNotWork)
                }
                total = size
                result.write(part)
                if (result.size().toLong() == total) {
                    val bytes = result.toByteArray()
                    if (epoch != generation) throw RuntimeFailure(words.accountChanged)
                    cache[Cached(session, item.key, revision)] = bytes
                    while (cache.values.sumOf { it.size.toLong() } > MAX_CACHE_BYTES && cache.size > 1) {
                        cache.remove(cache.keys.first())
                    }
                    return bytes
                }
            }
        }
        throw RuntimeFailure(words.didNotWork)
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
        const val PICTURE_REQUESTS = 4
    }
}
