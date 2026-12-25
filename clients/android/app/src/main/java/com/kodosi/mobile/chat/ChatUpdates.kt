package com.kodosi.mobile.chat

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.chat.dock.Queued
import com.kodosi.mobile.chat.steps.Reasoning

/** The body with other words. Null when it has no words that can grow, or when [edit] gives none. */
internal inline fun ChatBody.editText(edit: (String) -> String?): ChatBody? = when (this) {
    is ChatBody.Text -> edit(text)?.let { copy(text = it) }

    is ChatBody.Reasoning -> edit(text)?.let { copy(text = it) }

    is ChatBody.Tool -> when (val detail = tool.detail) {
        is ChatToolDetail.Plan -> edit(detail.text)?.let { detail.copy(text = it) }
        is ChatToolDetail.Command -> edit(detail.output)?.let { detail.copy(output = it) }
        else -> null
    }?.let { copy(tool = tool.copy(detail = it)) }

    else -> null
}

/** The words with this addition. Null when its cut does not fit them. */
internal fun ChatChange.Writing.appendTo(previous: String): String? {
    val words = previous + text
    val cut = clip ?: return words
    if (cut.head !in 0..words.length || cut.tail !in 0..(words.length - cut.head)) return null
    return words.take(cut.head) + cut.separator + words.takeLast(cut.tail)
}

/** Null when the update does not fit this chat. */
internal fun ChatSnapshot.applying(update: ChatUpdate): ChatSnapshot? {
    val items = items.toMutableList()
    var chat = this
    for (change in update.changes) {
        when (change) {
            is ChatChange.Insert -> {
                if (change.index !in 0..items.size) return null
                items.addAll(change.index, change.items)
            }

            is ChatChange.Item -> {
                val index = items.indexOfLast { it.id == change.item.id }
                if (index >= 0) items[index] = change.item else items += change.item
            }

            is ChatChange.Writing -> {
                val index = items.indexOfLast { it.id == change.id }
                val item = items.getOrNull(index) ?: return null
                items[index] = item.copy(body = item.body.editText(change::appendTo) ?: return null)
            }

            is ChatChange.Remove -> items.removeAll { it.id == change.id }

            is ChatChange.Asks -> chat = chat.copy(asks = change.asks)

            is ChatChange.Queued -> chat = chat.copy(queued = change.queued)

            is ChatChange.Tasks -> chat = chat.copy(tasks = change.tasks)

            is ChatChange.Helpers -> chat = chat.copy(helpers = change.helpers)

            is ChatChange.Commands -> chat = chat.copy(commands = change.commands)

            is ChatChange.Settings -> chat = chat.copy(settings = change.settings)

            is ChatChange.Peers -> chat = chat.copy(peers = change.peers)

            is ChatChange.Facts -> chat = chat.copy(facts = change.facts)

            is ChatChange.State -> chat = chat.copy(state = change.state, now = change.now)

            is ChatChange.Reset -> {
                items.clear()
                chat = chat.copy(
                    destination = change.destination,
                    rows = emptyList(),
                    asks = emptyList(),
                    tasks = emptyList(),
                    helpers = emptyList()
                )
            }
        }
    }
    val rows = update.outline?.let {
        if (it.from !in 0..chat.rows.size) return null
        chat.rows.take(it.from) + it.rows
    } ?: chat.rows
    return chat.copy(revision = update.revision, items = items, rows = rows)
}

@Stable
class ChatWriting internal constructor(text: String) {
    internal data class Version(val text: String, val rewritten: Int)

    internal var version by mutableStateOf(Version(text, 0))
        private set

    val text: String get() = version.text

    internal fun append(words: String) {
        version = version.copy(text = text + words)
    }

    internal fun set(words: String) {
        if (words == text) return
        version = Version(words, if (words.startsWith(text)) version.rewritten else version.rewritten + 1)
    }
}

/** The texts of a conversation that still grow. An addition goes to its text without a new copy of the conversation. */
internal class Writings {
    // A reconnect can replace a text that grows while the rows stay the same.
    private val open = mutableStateMapOf<String, ChatWriting>()

    operator fun get(id: String): ChatWriting? = open[id]

    fun clear() = open.clear()

    /** The chat with the words that came since. It looks only for these few texts, because a long chat has thousands of others. */
    fun into(chat: ChatSnapshot): ChatSnapshot {
        var items = chat.items
        for ((id, writing) in open) {
            val index = items.indexOfLast { it.id == id }
            val item = items.getOrNull(index) ?: continue
            if (writing.text == item.body.growing) continue
            val body = item.body.editText { writing.text } ?: continue
            items = items.toMutableList().also { it[index] = item.copy(body = body) }
        }
        return if (items === chat.items) chat else chat.copy(items = items)
    }

    /** Keeps the texts of [live], which is the words by the ID of their item. */
    fun follow(live: Map<String, String>) {
        open.keys.retainAll(live.keys)
        for ((id, words) in live) open.getOrPut(id) { ChatWriting(words) }.set(words)
    }
}

/** The words of a body that still grow. */
internal val ChatBody.growing: String?
    get() = when (this) {
        is ChatBody.Text -> text.takeIf { live }
        is ChatBody.Reasoning -> text.takeIf { live }
        is ChatBody.Tool -> tool.liveText
        else -> null
    }

/** Takes an update that only adds to these texts. False when it does more or does not fit: the chat takes it then. */
internal fun Writings.grow(update: ChatUpdate): Boolean {
    if (update.outline != null) return false
    val changes = update.changes.map { it as? ChatChange.Writing ?: return false }
    if (changes.any { this[it.id]?.text.isNullOrEmpty() }) return false
    for (change in changes) {
        val writing = this[change.id] ?: continue
        if (change.clip == null) {
            writing.append(change.text)
        } else {
            writing.set(change.appendTo(writing.text) ?: return false)
        }
    }
    return true
}
