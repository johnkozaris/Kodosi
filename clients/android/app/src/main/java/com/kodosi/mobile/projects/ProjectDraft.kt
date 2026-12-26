package com.kodosi.mobile.projects

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.chat.draft.MessageWords
import com.kodosi.mobile.chat.draft.UnsentWords

/** The message that a person writes in one project, and the one that is being posted. */
internal class ProjectDraft(val unsent: UnsentWords) {
    val words: TextFieldState get() = unsent.box
    var pending by mutableStateOf<ProjectMessage?>(null)
        private set

    private var refusal by mutableStateOf<String?>(null)

    /** Why the last message came back, for as long as the person has it in the box. */
    val returned: String? get() = refusal?.takeIf { pending == null && words.text.isNotBlank() }

    fun begin(message: ProjectMessage) {
        pending = message
        refusal = null
    }

    fun finish(request: String): Boolean {
        if (pending?.id != request) return false
        pending = null
        return true
    }

    fun fail(request: String, message: MessageWords, why: String) {
        if (!finish(request)) return
        refusal = why
        unsent.returned(message)
    }
}
