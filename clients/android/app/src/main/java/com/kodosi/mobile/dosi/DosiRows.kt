package com.kodosi.mobile.dosi

import com.kodosi.mobile.chat.thread.ChatFindHit
import com.kodosi.mobile.chat.thread.noteOf
import com.kodosi.mobile.projects.Project
import com.kodosi.mobile.sessions.RuntimeSession
import kotlinx.serialization.Serializable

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

/** What an item put on Dosi's canvas and is there now. */
internal fun DosiState.canvasShowing(item: DosiItem): DosiLine.Place? = lines.firstNotNullOfOrNull { it.place(item) }

/** A line of the thread with Dosi, as the runtime laid it out. */
sealed interface DosiRow {
    val key: String
    val items: List<DosiItem>
    val startsTurn: Boolean

    /** Dosi's canvas on the computer of this line. */
    val canvas: String?

    data class One(val item: DosiItem, override val startsTurn: Boolean, override val canvas: String?) : DosiRow {
        override val key get() = item.id
        override val items = listOf(item)
    }

    data class Work(
        override val items: List<DosiItem>,
        val plan: DosiLine.Work,
        override val startsTurn: Boolean,
        override val canvas: String?
    ) : DosiRow {
        override val key = "work.${items.first().id}"
    }

    data class File(
        override val items: List<DosiItem>,
        val shown: DosiLine.Place,
        override val startsTurn: Boolean,
        override val canvas: String?
    ) : DosiRow {
        override val key get() = items.first().id
    }

    /** The keys of an answer that stand below the files it made. */
    data class Foot(val item: DosiItem) : DosiRow {
        override val key = "foot.${item.id}"
        override val items = emptyList<DosiItem>()
        override val startsTurn get() = false
        override val canvas get() = null
    }
}

internal fun DosiRow.findCandidates(index: Int, query: String, store: DosiStore): List<ChatFindHit> {
    val hits = items.filter { store.writing(it.id) != null || it.matches(query) }.map { ChatFindHit(index, it.id) }
    if (hits.isNotEmpty()) return hits
    fun String?.has() = this?.contains(query, ignoreCase = true) == true
    val note = ((this as? DosiRow.One)?.item?.body as? DosiBody.Person)?.fromNote
    return when {
        this is DosiRow.File && shown.name.has() -> listOf(ChatFindHit(index, key))
        note?.text.has() -> listOf(ChatFindHit(index, noteOf(items.first().id)))
        else -> emptyList()
    }
}

private fun DosiItem.matches(query: String): Boolean {
    fun String?.has() = this?.contains(query, ignoreCase = true) == true
    return when (body) {
        is DosiBody.Person -> body.text.has() || body.fromNote?.name.has() || body.attachments.any { it.name.has() }
        is DosiBody.Text -> body.text.has()
        is DosiBody.Reasoning -> body.text.has()
        is DosiBody.Tool -> body.text.has() || body.output.has() || body.target?.value.has()
        is DosiBody.Question -> (body.options + body.answer.orEmpty() + body.question).any { it.has() }
        is DosiBody.Notice -> body.text.has()
    }
}

/** A line of the conversation, as the runtime laid it out. It names its items by their ID. */
@Serializable
data class DosiLine(
    val kind: Kind,
    val items: List<String>,
    /** The first item of the turn that begins here. */
    val start: String? = null,
    val work: Work? = null,
    val canvas: String? = null,
    /** What its items put on Dosi's canvas and is there now. */
    private val places: List<Place> = emptyList()
) {
    fun place(item: DosiItem) = places.find { it.item == item.id }

    @Serializable
    enum class Kind { ITEM, WORK, FILE, FOOTER }

    @Serializable
    data class Work(
        val running: Boolean,
        val summary: String? = null,
        val failed: Int,
        val seconds: Long,
        val edits: List<String>,
        val marks: List<String>,
        val touched: List<String>
    )

    @Serializable
    data class Place(val item: String, val session: String, val key: String, val name: String? = null)
}

/** The row that has the keys of the last answer. */
internal fun DosiState.keysAt(rows: List<DosiRow>): String? {
    val reply = items.lastOrNull { it.body is DosiBody.Text && !it.body.live }?.id
    return rows.lastOrNull { row ->
        (row is DosiRow.One && row.item.id == reply) || (row is DosiRow.Foot && row.item.id == reply)
    }?.key
}

/** The lines whose items this phone has read. */
fun DosiState.rows(): List<DosiRow> {
    val known = items.associateBy { it.id }
    return lines.mapNotNull { line ->
        val members = line.items.mapNotNull(known::get)
        val first = members.firstOrNull() ?: return@mapNotNull null
        val starts = line.start != null
        when (line.kind) {
            DosiLine.Kind.WORK -> line.work?.let { DosiRow.Work(members, it, starts, line.canvas) }
            DosiLine.Kind.FILE -> line.place(first)?.let { DosiRow.File(members, it, starts, line.canvas) }
            DosiLine.Kind.FOOTER -> DosiRow.Foot(first)
            DosiLine.Kind.ITEM -> DosiRow.One(first, starts, line.canvas)
        }
    }
}
