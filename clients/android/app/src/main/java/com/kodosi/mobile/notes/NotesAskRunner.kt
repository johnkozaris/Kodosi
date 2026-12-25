package com.kodosi.mobile.notes

import android.content.Context
import android.util.Base64
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.canvas.Canvas
import com.kodosi.mobile.chat.ChatBody
import com.kodosi.mobile.chat.ChatItem
import com.kodosi.mobile.chat.ChatNote
import com.kodosi.mobile.chat.TurnEnd
import com.kodosi.mobile.dosi.DosiItem
import com.kodosi.mobile.dosi.canvas
import com.kodosi.mobile.dosi.computer
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.RuntimeSession
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

internal class NotesAskRunner(
    private val model: AppModel,
    private val context: Context,
    private val scope: CoroutineScope,
    private val deliver: (String) -> Unit
) {
    private val jobs = LinkedHashMap<String, Job>()

    fun cancel(requestId: String) {
        jobs.remove(requestId)?.cancel()
    }

    fun cancelAll() {
        jobs.values.forEach { it.cancel() }
        jobs.clear()
    }

    suspend fun start(payload: JsonObject, side: Int, startedChat: String?): Boolean {
        val requestId = payload.string("requestId")?.takeIf { it.isNotBlank() } ?: return false
        val targetId = payload.string("targetId")?.takeIf { it.isNotBlank() } ?: return false
        val text = payload.string("text")?.trim().orEmpty()
        val rawInk = payload.string("ink")
        if (text.isEmpty() && rawInk.isNullOrEmpty()) return false
        val account = model.account.state.value
        if (!account.isReady || account.userId == null) return false

        val picture = if (!rawInk.isNullOrEmpty()) {
            prepareInk(context, rawInk, side) ?: return false
        } else {
            null
        }
        try {
            if (targetId == "dosi") {
                val computer = model.dosi.state.value.computer(account) ?: return false
                if (!model.dosi.state.value.connected || !account.online) return false
                val baselineTurns = model.dosi.state.value.items.mapTo(HashSet()) { it.turn }
                val baselineCanvas = canvasRevisions(model.dosi.state.value.canvas(account, computer)?.canvas)
                try {
                    model.dosi.send(text, computer, listOfNotNull(picture))
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (error: Exception) {
                    emit(requestId, "error", error = error.localizedMessage)
                    return false
                }
                jobs.remove(requestId)?.cancel()
                jobs[requestId] = scope.launch {
                    try {
                        watchDosi(requestId, text, computer.device, baselineTurns, baselineCanvas)
                    } finally {
                        jobs.remove(requestId)
                    }
                }
                return true
            }

            val session = model.sessions.state.value.sessions.firstOrNull {
                it.notesTarget(startedChat) == targetId
            } ?: return false
            if (!session.canControl) return false
            val chat = model.chats.chat(session.id)
            val baselineIds = chat.view.value.items.mapTo(HashSet()) { it.id }
            val baselineCanvas = canvasRevisions(session.canvas)
            val messageId = UuidV7.generate()
            val sent = chat.sendStandalone(
                text = text,
                promptFor = session.agent.name.lowercase() to session.incarnationId,
                pictures = listOfNotNull(picture?.file),
                messageId = messageId
            )
            if (!sent) return false
            jobs.remove(requestId)?.cancel()
            jobs[requestId] = scope.launch {
                try {
                    watchSession(requestId, session, text, messageId, baselineIds, baselineCanvas)
                } finally {
                    jobs.remove(requestId)
                }
            }
            return true
        } finally {
            picture?.discard()
        }
    }

    private suspend fun watchDosi(
        requestId: String,
        sentText: String,
        device: String,
        baselineTurns: Set<String>,
        baselineCanvas: Map<String, Long>
    ) {
        var myTurn: String? = null
        var seenBusy = false
        val deadline = System.currentTimeMillis() + TIMEOUT_MILLIS
        while (System.currentTimeMillis() < deadline) {
            val state = model.dosi.state.value
            val items = state.items
            if (myTurn == null) {
                myTurn = locateDosiTurn(items, baselineTurns, sentText)
            }
            val turn = myTurn
            if (turn != null) {
                val turnItems = items.filter { it.turn == turn }
                val hasLive = turnItems.any { item ->
                    when (item.body.string("kind")) {
                        "text", "reasoning" -> item.body.flag("live")
                        "tool" -> item.body.string("status") == "running"
                        else -> false
                    }
                }
                val laterTurn = items.lastOrNull()?.let { it.turn != turn && it.turn !in baselineTurns } == true
                if (state.busy) seenBusy = true
                val texts = turnItems.mapNotNull { item ->
                    if (item.body.string("kind") == "text") {
                        item.body.string("text")?.trim()?.takeIf { it.isNotEmpty() }
                    } else {
                        null
                    }
                }
                val failure = turnItems.mapNotNull { item ->
                    if (item.body.string("kind") == "notice") {
                        val tone = item.body.string("tone")
                        if (tone == "failed" || tone == "stopped") item.body.string("text") ?: tone else null
                    } else {
                        null
                    }
                }.lastOrNull()
                val finished =
                    !hasLive && (laterTurn || (!state.busy && (seenBusy || texts.isNotEmpty() || failure != null)))
                if (finished) {
                    val replyText = texts.joinToString("\n\n")
                    val dosiCanvas = state.canvases.firstOrNull { it.hostDeviceId == device && it.isOwner }
                        ?: state.canvas(model.account.state.value)
                    val artwork = loadNewArtwork(dosiCanvas, emptyList(), baselineCanvas)
                    if (replyText.isEmpty() && artwork == null) {
                        emit(requestId, "error", error = failure)
                    } else {
                        emit(
                            requestId,
                            "done",
                            text = replyText.takeIf { it.isNotEmpty() },
                            artwork = artwork
                        )
                    }
                    return
                }
            }
            delay(POLL_MILLIS)
        }
        emit(requestId, "error")
    }

    private suspend fun watchSession(
        requestId: String,
        initialSession: RuntimeSession,
        sentText: String,
        messageId: String,
        baselineIds: Set<String>,
        baselineCanvas: Map<String, Long>
    ) {
        val chat = model.chats.chat(initialSession.id)
        val watcher = scope.launch { chat.watch() }
        try {
            var myPersonId: String? = null
            val deadline = System.currentTimeMillis() + TIMEOUT_MILLIS
            while (System.currentTimeMillis() < deadline) {
                val view = chat.view.value
                if (view.failure != null && myPersonId == null) {
                    emit(requestId, "error", error = view.failure)
                    return
                }
                val items = view.items
                if (myPersonId == null) {
                    myPersonId = locateSessionPrompt(items, messageId, baselineIds, sentText)
                }
                val personId = myPersonId
                val startIdx = if (personId != null) items.indexOfFirst { it.id == personId } else -1
                if (startIdx >= 0) {
                    val slice = turnSlice(startIdx, items)
                    val texts = slice.items.mapNotNull { item ->
                        (item.body as? ChatBody.Text)?.text?.trim()?.takeIf { it.isNotEmpty() }
                    }
                    val hasLive = slice.items.any { (it.body as? ChatBody.Text)?.live == true }
                    val canvasKeys = slice.items.mapNotNull { (it.body as? ChatBody.CanvasFile)?.key }
                    val failedNote = slice.items.mapNotNull { item ->
                        ((item.body as? ChatBody.Note)?.note as? ChatNote.Failed)?.error
                    }.lastOrNull()
                    val finished = !hasLive && (
                        slice.ended != null ||
                            slice.followedByNextPerson ||
                            (!view.working && (texts.isNotEmpty() || canvasKeys.isNotEmpty() || failedNote != null))
                        )
                    if (finished) {
                        if (slice.ended != null && slice.ended != TurnEnd.DONE && texts.isEmpty() &&
                            canvasKeys.isEmpty()
                        ) {
                            emit(requestId, "error", error = failedNote)
                            return
                        }
                        val replyText = texts.joinToString("\n\n")
                        val currentSession = model.sessions.state.value.sessions.firstOrNull {
                            it.id == initialSession.id
                        } ?: initialSession
                        val artwork = loadNewArtwork(currentSession, canvasKeys, baselineCanvas)
                        if (replyText.isEmpty() && artwork == null) {
                            emit(requestId, "error", error = failedNote)
                        } else {
                            emit(
                                requestId,
                                "done",
                                text = replyText.takeIf { it.isNotEmpty() },
                                artwork = artwork
                            )
                        }
                        return
                    }
                }
                delay(POLL_MILLIS)
            }
            emit(requestId, "error")
        } finally {
            watcher.cancel()
        }
    }

    private suspend fun loadNewArtwork(
        session: RuntimeSession?,
        preferredKeys: List<String>,
        baseline: Map<String, Long>
    ): JsonObject? {
        val items = session?.canvas?.items ?: return null
        val preferred = preferredKeys.toSet()
        val picked = items.filter { item ->
            if (item.kind != "picture" || item.missing) return@filter false
            val limit = if (item.name.endsWith(".svg", ignoreCase = true)) MAX_SVG_BYTES else MAX_ARTWORK_BYTES
            if (item.bytes <= 0L || item.bytes > limit) return@filter false
            item.key in preferred || baseline[item.key] != item.revision
        }.sortedWith(
            compareByDescending<com.kodosi.mobile.canvas.CanvasItem> {
                it.name.endsWith(".ink.svg", ignoreCase = true)
            }.thenByDescending { it.changed }
        ).firstOrNull() ?: return null

        val bytes = runCatching { model.canvas.content(session.id, picked) }.getOrNull() ?: return null
        if (bytes.isEmpty()) return null
        val ext = picked.name.substringAfterLast('.', "").lowercase()
        val mime = when (ext) {
            "svg" -> "image/svg+xml"
            "jpg", "jpeg" -> "image/jpeg"
            "webp" -> "image/webp"
            "gif" -> "image/gif"
            else -> "image/png"
        }
        return fields(
            "name" to picked.name,
            "mime" to mime,
            "data" to Base64.encodeToString(bytes, Base64.NO_WRAP)
        )
    }

    private fun emit(
        requestId: String,
        status: String,
        text: String? = null,
        artwork: JsonObject? = null,
        error: String? = null
    ) {
        val map = linkedMapOf<String, kotlinx.serialization.json.JsonElement>(
            "requestId" to JsonPrimitive(requestId),
            "status" to JsonPrimitive(status)
        )
        if (text != null) map["text"] = JsonPrimitive(text)
        if (artwork != null) map["artwork"] = artwork
        if (error != null) map["error"] = JsonPrimitive(error)
        deliver(JsonObject(map).toString())
    }

    internal data class Slice(val items: List<ChatItem>, val ended: TurnEnd?, val followedByNextPerson: Boolean)

    companion object {
        private const val POLL_MILLIS = 250L
        private const val TIMEOUT_MILLIS = 300_000L
        private const val MAX_SVG_BYTES = 160L * 1024L
        private const val MAX_ARTWORK_BYTES = 4L * 1024L * 1024L

        internal fun turnSliceForTest(startIndex: Int, items: List<ChatItem>): Slice = turnSlice(startIndex, items)

        private fun canvasRevisions(canvas: Canvas?): Map<String, Long> =
            canvas?.items.orEmpty().associate { it.key to it.revision }

        private fun locateDosiTurn(items: List<DosiItem>, baselineTurns: Set<String>, sentText: String): String? {
            for (item in items) {
                if (item.turn in baselineTurns) continue
                if (item.body.string("kind") == "person" && item.body.string("text")?.trim() == sentText) {
                    return item.turn
                }
            }
            for (item in items) {
                if (item.turn in baselineTurns) continue
                if (item.body.string("kind") == "person") return item.turn
            }
            return null
        }

        private fun locateSessionPrompt(
            items: List<ChatItem>,
            messageId: String,
            baselineIds: Set<String>,
            sentText: String
        ): String? {
            if (items.any { it.id == messageId }) return messageId
            for (item in items) {
                if (item.id in baselineIds) continue
                val body = item.body as? ChatBody.Person ?: continue
                if (body.text.trim() == sentText) return item.id
            }
            for (item in items) {
                if (item.id in baselineIds) continue
                if (item.body is ChatBody.Person) return item.id
            }
            return null
        }

        private fun turnSlice(startIndex: Int, items: List<ChatItem>): Slice {
            val collected = ArrayList<ChatItem>()
            for (i in (startIndex + 1) until items.size) {
                val item = items[i]
                when (val body = item.body) {
                    is ChatBody.Person -> return Slice(collected, null, true)
                    is ChatBody.Turn -> return Slice(collected, body.end, false)
                    else -> collected.add(item)
                }
            }
            return Slice(collected, null, false)
        }
    }
}
