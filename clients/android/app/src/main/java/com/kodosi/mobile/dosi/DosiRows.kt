package com.kodosi.mobile.dosi

import com.kodosi.mobile.chat.ChatFindHit
import com.kodosi.mobile.projects.Project
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.objects
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.strings
import com.kodosi.mobile.sessions.RuntimeSession
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject

internal data class DosiTargetRef(val kind: String, val value: String)

internal fun DosiItem.targetRef(): DosiTargetRef? {
    val t = body["target"] as? JsonObject ?: return null
    val kind = t.string("kind") ?: return null
    val value = t.string("value").orEmpty()
    return DosiTargetRef(kind, value)
}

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

private val DosiItem.destination: JsonObject?
    get() = if (body.string("action") == "show") (body["target"] as? JsonObject)?.get("canvas") as? JsonObject else null

fun DosiState.canvasShowing(item: DosiItem): DosiCanvasTarget? {
    val target = item.destination ?: return null
    val device = target.string("device")?.takeIf(String::isNotBlank) ?: return null
    val session = canvases.singleOrNull { it.dosi && it.isOwner && it.hostDeviceId == device } ?: return null
    val canvas = session.canvas ?: return null
    val key = target.string("key") ?: return null
    if (key == "browser" || key == "screen") {
        return if (canvas.holds(key)) DosiCanvasTarget(session.id, key) else null
    }
    if (item.body.string("status") != "done") return null
    return canvas.availableFile(key)?.let { DosiCanvasTarget(session.id, key, it.name) }
}

data class DosiCanvasTarget(val session: String, val key: String, val fileName: String? = null)

data class DosiRow(
    val key: String,
    val items: List<DosiItem>,
    val kind: Kind = Kind.ITEM,
    val startsTurn: Boolean = false,
    val shown: DosiCanvasTarget? = null,
    val work: DosiWorkPlan? = null,
    val footerText: String? = null,
    val footerItemId: String? = null
) {
    enum class Kind { ITEM, WORK, FILE, FOOTER }

    internal fun findCandidates(index: Int, query: String, store: DosiStore): List<ChatFindHit> {
        val hits = items.mapNotNull { item ->
            val writing = store.writing(item.id)
            if (writing != null || item.matches(query)) ChatFindHit(index, item.id) else null
        }
        if (hits.isNotEmpty() || shown?.fileName?.contains(query, ignoreCase = true) != true) return hits
        return listOf(ChatFindHit(index, key))
    }
}

private fun DosiItem.matches(query: String): Boolean {
    fun String?.has() = this?.contains(query, ignoreCase = true) == true
    return body.string("text").has() || body.string("output").has() || body.string("question").has() ||
        targetRef()?.value.has() || body.strings("options").any { it.has() } ||
        body.strings("answer").any { it.has() } || body.objects("attachments").any { it.string("name").has() }
}

@Serializable
private data class Entry(
    val turn: String,
    val at: Long,
    val kind: String,
    val computer: String? = null,
    val live: Boolean = false,
    val empty: Boolean = false,
    val answered: Boolean = false,
    val status: String? = null,
    val action: String? = null,
    val seconds: Long? = null,
    val target: List<String>? = null,
    val file: List<String>? = null
)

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

fun DosiState.rows(): List<DosiRow> {
    if (items.isEmpty()) return emptyList()
    val targets = items.map { canvasShowing(it) }
    val entries = items.mapIndexed { index, item ->
        val body = item.body
        Entry(
            turn = item.turn,
            at = item.at,
            status = body.string("status"),
            action = body.string("action"),
            seconds = body.number("seconds"),
            target = item.targetRef()?.let { listOf(it.kind, it.value) },
            kind = body.string("kind").orEmpty(),
            computer = item.computer,
            live = body.flag("live"),
            empty = body.string("text").isNullOrEmpty(),
            answered = body["answer"]?.let { it != JsonNull } == true,
            file = targets[index]?.takeIf { it.fileName != null }?.let { listOf(it.session, it.key) }
        )
    }
    val data = RuntimeJson.encodeToString(entries).encodeToByteArray()
    val answer = NativeRuntime.dosiRows(data, busy) ?: return emptyList()
    return RuntimeJson.decodeFromString<List<Row>>(answer.decodeToString()).map { row ->
        val index = row.items.first()
        val item = items[index]
        val starts = row.start != null
        when (row.kind) {
            "work" -> DosiRow("work.${item.id}", row.items.map(items::get), DosiRow.Kind.WORK, starts, work = row.work)

            "file" -> DosiRow(item.id, row.items.map(items::get), DosiRow.Kind.FILE, starts, targets[index])

            "footer" -> DosiRow(
                "foot.${item.id}",
                emptyList(),
                DosiRow.Kind.FOOTER,
                footerText = item.body.string("text"),
                footerItemId = item.id
            )

            else -> DosiRow(item.id, listOf(item), startsTurn = starts)
        }
    }
}
