package com.kodosi.mobile.chat.draft

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.placeCursorAtEnd
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.value
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

/** Where a person writes words that are not sent yet, as the engine names it. */
internal object DraftPlace {
    val dosi = fields("in" to "dosi")

    /** The first words of a new session. */
    val launcher = fields("in" to "launcher")

    fun project(id: String) = fields("in" to "project", "projectId" to id)

    fun chat(session: String, conversation: String) =
        fields("in" to "chat", "sessionId" to session, "conversation" to conversation)

    /** The message box under the terminal of a session. */
    fun terminal(session: String) = fields("in" to "terminal", "sessionId" to session)
}

/** What a person wrote for a message. Literal words are no command, although they begin with a slash. */
@Serializable
internal data class MessageWords(val text: String = "", val literal: Boolean = false) {
    val json: JsonObject get() = fields("text" to text, "literal" to literal)
}

/** What a person wrote in one place and has not sent. The engine keeps it there and has the rules for it. */
@Stable
internal class UnsentWords(private val commands: CommandSink, private val scope: CoroutineScope) {
    val box = TextFieldState()
    private var words by mutableStateOf(MessageWords())

    /** Where the engine keeps them, once what it kept there is here. */
    var place: JsonObject? = null
        private set
    private var opening: Job? = null
    private var lent: MessageWords? = null
    private val typing = scope.launch(start = CoroutineStart.UNDISPATCHED) {
        snapshotFlow { box.text.toString() }.collect { now() }
    }

    val literal: Boolean get() = words.literal && words.text.contentEquals(box.text)

    /** The words as the box has them. Only typing can make a slash at the start a command. */
    fun now(): MessageWords {
        val typed = box.text.toString()
        if (typed != words.text) {
            words = MessageWords(typed)
            save()
        }
        return words
    }

    /** Adds words from elsewhere, such as dictation. */
    fun append(text: String) = put(step(fields("type" to "append", "text" to text)))

    /** Adds words that stand on a line of their own, such as a question about something on the canvas. */
    fun line(text: String) = put(step(fields("type" to "line", "text" to text)))

    /** This arrived. What was written since then stays. */
    fun sent(message: MessageWords) = put(step(fields("type" to "sent", "draft" to message.json)))

    /** Empties the box for the next message. The engine keeps these words until [settle] says how they went. */
    fun lend(): String {
        val out = now()
        lent = out
        put(MessageWords())
        return out.text
    }

    /** They arrived, or they come back and stand above what was written since. */
    fun settle(arrived: Boolean) {
        val out = lent ?: return
        now()
        lent = null
        if (arrived) save() else put(step(fields("type" to "returned", "draft" to out.json)))
    }

    /** Shows what the engine keeps at a place, and keeps the words there from now on. */
    fun open(next: JsonObject) {
        if (place == next || opening?.isActive == true) return
        opening = scope.launch(start = CoroutineStart.UNDISPATCHED) {
            val kept = try {
                commands.request("draft.read", fields("place" to next)).value<MessageWords>("draft")
            } catch (_: RuntimeFailure) {
                return@launch
            }
            move(next, kept)
        }
    }

    /** What was begun before any place was known stands behind the words that the engine kept for the first one. */
    fun move(next: JsonObject?, kept: MessageWords = MessageWords()) {
        now()
        if (place == next) return
        if (place != null) clear()
        place = next
        val both = step(fields("type" to "join", "kept" to kept.json))
        show(both)
        if (both != kept) save()
    }

    /** The person is gone from this phone. */
    fun forget() {
        opening?.cancel()
        place = null
        lent = null
        clear()
    }

    fun close() {
        forget()
        typing.cancel()
    }

    private fun clear() = show(MessageWords())

    private fun step(action: JsonObject): MessageWords {
        val next = rule(now().json.toString().encodeToByteArray(), action.toString().encodeToByteArray())
        return if (next == null) words else RuntimeJson.decodeFromString(next.decodeToString())
    }

    private fun put(next: MessageWords) {
        if (next == now()) return
        show(next)
        save()
    }

    private fun show(next: MessageWords) {
        words = next
        box.edit {
            // What stays keeps its place under the cursor.
            if (asCharSequence().endsWith(next.text)) {
                replace(0, length - next.text.length, "")
            } else {
                replace(0, length, next.text)
                placeCursorAtEnd()
            }
        }
    }

    private fun save() {
        val kept = place ?: return
        if (lent == null) commands.send("draft.save", fields("place" to kept, "draft" to words.json))
    }

    companion object {
        /** Tests run without the engine and put their own rule in its place. */
        var rule: (ByteArray, ByteArray) -> ByteArray? = { draft, action -> NativeRuntime.draftStep(draft, action) }
    }
}
