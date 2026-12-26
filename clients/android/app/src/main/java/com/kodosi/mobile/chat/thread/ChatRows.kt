package com.kodosi.mobile.chat.thread

import com.kodosi.mobile.chat.ChatBody
import com.kodosi.mobile.chat.ChatEnd
import com.kodosi.mobile.chat.ChatItem
import com.kodosi.mobile.chat.ChatNote
import com.kodosi.mobile.chat.ChatRowPlan
import com.kodosi.mobile.chat.ChatSnapshot
import com.kodosi.mobile.chat.ChatTool
import com.kodosi.mobile.chat.ChatToolDetail
import com.kodosi.mobile.chat.ChatTrail
import com.kodosi.mobile.chat.ChatWords
import com.kodosi.mobile.chat.steps.Sources

/** A line of the thread: what the runtime laid out, with the days and the header of the agent between. */
internal sealed interface ChatRow {
    val id: String

    data class Day(override val id: String, val at: Long) : ChatRow

    /** The header of the agent over what it did. */
    data class Head(override val id: String, val at: Long) : ChatRow

    data class Person(
        override val id: String,
        val at: Long,
        val said: ChatBody.Person,
        val mine: Boolean,
        val opens: Boolean = true,
        val closes: Boolean = true
    ) : ChatRow

    data class Work(override val id: String, val items: List<ChatItem>, val trail: ChatTrail) : ChatRow

    data class Item(override val id: String, val body: ChatBody, val live: Boolean, val end: ChatEnd?) : ChatRow {
        /** The answer or the plan that a person can copy or hear. */
        val words: String? get() = body.words
        val apart: Boolean
            get() = (body as? ChatBody.Note)?.note.let { it == ChatNote.Compacted || it == ChatNote.Reverted }
    }

    data class Foot(override val id: String, val end: ChatEnd, val words: String?) : ChatRow

    data object Now : ChatRow {
        override val id = "live"
    }
}

private val ChatBody.words: String?
    get() = (this as? ChatBody.Text)?.text ?: ((this as? ChatBody.Tool)?.tool?.detail as? ChatToolDetail.Plan)?.text

internal fun chatRows(chat: ChatSnapshot, me: String?): List<ChatRow> = buildList {
    var anchor = "start"
    var grouped = false
    var day: LongRange? = null
    fun head(at: Long) {
        if (!grouped) add(ChatRow.Head("head.$anchor", at))
        grouped = true
    }
    fun apart(id: String) {
        grouped = false
        anchor = id
    }
    fun person(id: String, at: Long, said: ChatBody.Person) {
        apart(id)
        val mine = said.relay == null && (me == null || said.by == null || said.by.id == me)
        val previous = (lastOrNull() as? ChatRow.Person)?.takeIf {
            it.said.relay == null && said.relay == null && it.mine == mine && it.said.by?.id == said.by?.id
        }
        if (previous != null) this[lastIndex] = previous.copy(closes = false)
        add(ChatRow.Person(id, at, said, mine, opens = previous == null))
    }
    var last = 0L
    for (line in chat.rows) {
        val item = chat.items.getOrNull(line.item) ?: continue
        val said = item.body as? ChatBody.Person
        val row = if (said == null) line.row(item, chat.items) ?: continue else null
        last = item.at
        if (item.at > 0 && (day == null || item.at !in day)) {
            if (day != null) {
                // A new day starts the agent's block again, under its header, as on the other apps.
                apart("day.${item.id}")
                add(ChatRow.Day(anchor, item.at))
            }
            day = ChatWords.dayOf(item.at)
        }
        said?.let { person(item.id, item.at, it) }
        if (row == null) continue
        if (row is ChatRow.Item && row.apart) apart(row.id) else head(item.at)
        add(row)
    }
    chat.queued.firstOrNull { it.starting }?.let {
        last = 0
        val said = ChatBody.Person(it.text, it.fromNote, it.by, null, it.mentions, it.handoff, it.pictures, it.files)
        person(it.id, 0, said)
    }
    if (chat.now != null) {
        head(last.takeIf { it > 0 } ?: System.currentTimeMillis())
        add(ChatRow.Now)
    }
}

private fun ChatRowPlan.row(item: ChatItem, items: List<ChatItem>): ChatRow? {
    val members = listOf(item) + rest.filter { it.start in 0 until it.end && it.end <= items.size }
        .flatMap { items.subList(it.start, it.end) }
    if (work != null) return ChatRow.Work("work.${item.id}", members, work)
    val body = item.body
    return when {
        body is ChatBody.Turn -> end?.let { ChatRow.Foot(item.id, it, null) }

        end?.separate == true -> body.words?.let { ChatRow.Foot("foot.${item.id}", end, it) }

        body is ChatBody.Sources -> {
            val sources = members.flatMap { (it.body as? ChatBody.Sources)?.sources.orEmpty() }
            ChatRow.Item(item.id, ChatBody.Sources(sources), live, end)
        }

        body is ChatBody.Tool && body.words == null -> null

        else -> ChatRow.Item(item.id, body, live, end)
    }
}

internal val List<ChatItem>.tools: List<ChatTool> get() = mapNotNull { (it.body as? ChatBody.Tool)?.tool }
