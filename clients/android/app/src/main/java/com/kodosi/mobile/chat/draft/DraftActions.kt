package com.kodosi.mobile.chat.draft

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.compositionLocalOf
import com.kodosi.mobile.chat.SessionChat

/** Takes the words of a message into the draft: as a quote, or as they are when nothing is written yet. */
internal class DraftActions(private val draft: TextFieldState, private val write: (String) -> Unit) {
    val empty: Boolean get() = draft.text.isEmpty()

    fun quote(words: String) {
        val quote = words.lineSequence().joinToString("\n") { "> $it" }
        write((if (empty) "" else "\n\n") + quote + "\n\n")
    }

    fun reuse(words: String) {
        if (empty) write(words)
    }
}

internal val LocalDraftActions = compositionLocalOf<DraftActions?> { null }

internal fun SessionChat.messageActions(destination: String, talking: () -> Boolean): DraftActions =
    DraftActions(draft.words) { words ->
        val current = view.value
        if (current.canWriteMessage && current.chat?.destination == destination &&
            !talking()
        ) {
            write(words)
        }
    }
