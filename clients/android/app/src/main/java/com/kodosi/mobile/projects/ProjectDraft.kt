package com.kodosi.mobile.projects

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.chat.draft.UnsentWords

/** The message that a person writes in one project, and the one that is being posted. */
internal class ProjectDraft(val unsent: UnsentWords) {
    val words: TextFieldState get() = unsent.box
    var pending by mutableStateOf<ProjectMessage?>(null)
        private set

    /** Why the last message came back into the box. */
    var failure by mutableStateOf<String?>(null)
        private set

    fun begin(message: ProjectMessage) {
        pending = message
        failure = null
    }

    fun finish(request: String, error: String? = null) {
        if (pending?.id != request) return
        pending = null
        failure = error
        unsent.settle(arrived = error == null)
    }
}
