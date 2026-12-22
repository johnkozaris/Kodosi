package com.kodosi.mobile.chat

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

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

/** The texts of a chat that still grow. Each addition goes to its text without a new copy of the chat. */
internal class ChatWritings {
    private val open = HashMap<String, ChatWriting>()

    operator fun get(id: String): ChatWriting? = open[id]

    fun clear() = open.clear()

    /** Takes an update that only adds to these texts. False means that it does more, and nothing was taken. */
    fun grow(update: ChatUpdate): Boolean {
        if (update.outline != null) return false
        for (change in update.changes) {
            if (change !is ChatChange.Writing || open[change.id]?.text.isNullOrEmpty()) return false
        }
        for (change in update.changes) {
            if (change is ChatChange.Writing) {
                val writing = open.getValue(change.id)
                if (change.clip == null) writing.append(change.text) else writing.set(change.appendTo(writing.text))
            }
        }
        return true
    }

    /** The chat with the words that came since. */
    fun into(chat: ChatSnapshot): ChatSnapshot {
        var items: MutableList<ChatItem>? = null
        for ((id, writing) in open) {
            val index = chat.items.indexOfLast { it.id == id }
            val item = chat.items.getOrNull(index) ?: continue
            val body = when (val body = item.body) {
                is ChatBody.Text -> body.takeIf { it.text.length != writing.text.length }?.copy(text = writing.text)

                is ChatBody.Reasoning ->
                    body.takeIf { it.text.length != writing.text.length }?.copy(text = writing.text)

                is ChatBody.Tool -> body.takeIf { it.tool.liveText != writing.text }?.editText { writing.text }

                else -> null
            } ?: continue
            val changed = items ?: chat.items.toMutableList().also { items = it }
            changed[index] = item.copy(body = body)
        }
        return items?.let { chat.copy(items = it) } ?: chat
    }

    fun follow(items: List<ChatItem>) {
        val live = HashMap<String, String>()
        for (item in items) {
            val words = when (val body = item.body) {
                is ChatBody.Text -> body.text.takeIf { body.live }
                is ChatBody.Reasoning -> body.text.takeIf { body.live }
                is ChatBody.Tool -> body.tool.liveText
                else -> null
            }
            if (words == null) live.remove(item.id) else live[item.id] = words
        }
        open.keys.retainAll(live.keys)
        for ((id, words) in live) open.getOrPut(id) { ChatWriting(words) }.set(words)
    }
}
