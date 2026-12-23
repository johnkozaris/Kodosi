package com.kodosi.mobile.dosi

import com.kodosi.mobile.chat.ChatFindHit
import com.kodosi.mobile.projects.Project
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.sessions.RuntimeSession
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

/** The one thing that a step names by its ID, the end of its ID, or its name. */
private fun <T> List<T>.referred(reference: String, id: (T) -> String, name: (T) -> String): T? {
    if (reference.isEmpty()) return null
    val named = filter {
        id(it) == reference || (reference.length >= 4 && id(it).endsWith(reference)) ||
            name(it).equals(reference, ignoreCase = true)
    }
    return named.singleOrNull { id(it) == reference || name(it) == reference } ?: named.singleOrNull()
}

internal fun List<RuntimeSession>.matchSession(reference: String) = referred(reference, { it.id }, { it.name })

internal fun List<Project>.matchProject(reference: String) = referred(reference, { it.id }, { it.name })

fun DosiState.canvasShowing(item: DosiItem): DosiCanvasTarget? {
    val tool = (item.body as? DosiBody.Tool)?.takeIf { it.action == DosiBody.Action.SHOW } ?: return null
    val place = tool.target?.canvas ?: return null
    val device = place.device?.takeIf(String::isNotBlank) ?: return null
    val session = canvases.singleOrNull { it.dosi && it.isOwner && it.hostDeviceId == device } ?: return null
    val canvas = session.canvas ?: return null
    if (place.key == "browser" || place.key == "screen") {
        return if (canvas.holds(place.key)) DosiCanvasTarget(session.id, place.key) else null
    }
    if (tool.status != DosiBody.Status.DONE) return null
    return canvas.availableFile(place.key)?.let { DosiCanvasTarget(session.id, place.key, it.name) }
}

data class DosiCanvasTarget(val session: String, val key: String, val fileName: String? = null)

/** A line of the thread with Dosi, as the runtime laid it out. */
sealed interface DosiRow {
    val key: String
    val items: List<DosiItem>
    val startsTurn: Boolean

    data class One(val item: DosiItem, override val startsTurn: Boolean) : DosiRow {
        override val key get() = item.id
        override val items = listOf(item)
    }

    data class Work(override val items: List<DosiItem>, val plan: DosiWorkPlan, override val startsTurn: Boolean) :
        DosiRow {
        override val key = "work.${items.first().id}"
    }

    data class File(override val items: List<DosiItem>, val shown: DosiCanvasTarget, override val startsTurn: Boolean) :
        DosiRow {
        override val key get() = items.first().id
    }

    /** The keys of an answer that stand below the files it made. */
    data class Foot(val item: DosiItem) : DosiRow {
        override val key = "foot.${item.id}"
        override val items = emptyList<DosiItem>()
        override val startsTurn get() = false
    }
}

internal fun DosiRow.findCandidates(index: Int, query: String, store: DosiStore): List<ChatFindHit> {
    val hits = items.filter { store.writing(it.id) != null || it.matches(query) }.map { ChatFindHit(index, it.id) }
    val named = this is DosiRow.File && shown.fileName?.contains(query, ignoreCase = true) == true
    return hits.ifEmpty { if (named) listOf(ChatFindHit(index, key)) else emptyList() }
}

private fun DosiItem.matches(query: String): Boolean {
    fun String?.has() = this?.contains(query, ignoreCase = true) == true
    return when (body) {
        is DosiBody.Person -> body.text.has() || body.attachments.any { it.name.has() }
        is DosiBody.Text -> body.text.has()
        is DosiBody.Reasoning -> body.text.has()
        is DosiBody.Tool -> body.text.has() || body.output.has() || body.target?.value.has()
        is DosiBody.Question -> (body.options + body.answer.orEmpty() + body.question).any { it.has() }
        is DosiBody.Notice -> body.text.has()
    }
}

/** What the runtime needs to know of an item to lay the thread out. */
private fun DosiItem.outline(shown: DosiCanvasTarget?): JsonObject {
    val tool = body as? DosiBody.Tool
    val (kind, text) = when (body) {
        is DosiBody.Person -> "person" to body.text
        is DosiBody.Text -> "text" to body.text
        is DosiBody.Reasoning -> "reasoning" to body.text
        is DosiBody.Tool -> "tool" to body.text
        is DosiBody.Question -> "question" to null
        is DosiBody.Notice -> "notice" to body.text
    }
    return fields(
        "turn" to turn,
        "at" to at,
        "kind" to kind,
        "computer" to computer,
        "live" to (tool == null && body.live),
        "empty" to text.isNullOrEmpty(),
        "answered" to ((body as? DosiBody.Question)?.answer != null),
        "status" to tool?.status,
        "action" to tool?.action,
        "seconds" to (body as? DosiBody.Reasoning)?.seconds,
        "target" to tool?.target?.let { listOf(it.kind, it.value) },
        "file" to shown?.takeIf { it.fileName != null }?.let { listOf(it.session, it.key) }
    )
}

@Serializable
data class DosiWorkPlan(
    val running: Boolean,
    val summary: String? = null,
    val failed: Int,
    val seconds: Long,
    val edits: List<Int>,
    val marks: List<Int>,
    val touched: List<Int>
)

@Serializable
private data class Row(val kind: String, val items: List<Int>, val start: Int? = null, val work: DosiWorkPlan? = null)

/** Dosi works, and nothing of what it says or does shows yet. */
internal val DosiState.thinks: Boolean
    get() = snapshot?.state == DosiSnapshot.State.WORKING && questions.isEmpty() &&
        items.asReversed().takeWhile { it.turn == items.last().turn }.none { it.body.live }

/** The row that has the keys of the last answer. */
internal fun DosiState.keysAt(rows: List<DosiRow>): String? {
    val reply = items.lastOrNull { it.body is DosiBody.Text && !it.body.live }?.id
    return rows.lastOrNull { row ->
        (row is DosiRow.One && row.item.id == reply) || (row is DosiRow.Foot && row.item.id == reply)
    }?.key
}

fun DosiState.rows(): List<DosiRow> {
    if (items.isEmpty()) return emptyList()
    val targets = items.map { canvasShowing(it) }
    val data = JsonArray(items.mapIndexed { index, item -> item.outline(targets[index]) }).toString()
    val answer = NativeRuntime.dosiRows(data.encodeToByteArray(), busy) ?: return emptyList()
    return RuntimeJson.decodeFromString<List<Row>>(answer.decodeToString()).mapNotNull { row ->
        val first = row.items.first()
        val members = row.items.map(items::get)
        val starts = row.start != null
        when (row.kind) {
            "work" -> row.work?.let { DosiRow.Work(members, it, starts) }
            "file" -> targets[first]?.let { DosiRow.File(members, it, starts) }
            "footer" -> DosiRow.Foot(items[first])
            else -> DosiRow.One(items[first], starts)
        }
    }
}
