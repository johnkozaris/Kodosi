package com.kodosi.mobile.chat

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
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

/** The texts of a conversation that still grow. An addition goes to its text without a new copy of the conversation. */
internal class Writings {
    // A reconnect can replace a text that grows while the rows stay the same.
    private val open = mutableStateMapOf<String, ChatWriting>()

    operator fun get(id: String): ChatWriting? = open[id]

    fun clear() = open.clear()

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

/** Takes an update that only adds to these texts. False means that it does more, and nothing was taken. */
internal fun Writings.grow(update: ChatUpdate): Boolean {
    if (update.outline != null) return false
    val changes = update.changes.map { it as? ChatChange.Writing ?: return false }
    if (changes.any { this[it.id]?.text.isNullOrEmpty() }) return false
    for (change in changes) {
        val writing = this[change.id] ?: continue
        if (change.clip == null) writing.append(change.text) else writing.set(change.appendTo(writing.text))
    }
    return true
}

/** The chat with the words that came since. */
internal fun Writings.into(chat: ChatSnapshot): ChatSnapshot {
    val items = chat.items.map { item ->
        val words = this[item.id]?.text
        if (words == null || words == item.body.growing) item else item.copy(body = item.body.editText { words })
    }
    return if (items == chat.items) chat else chat.copy(items = items)
}
