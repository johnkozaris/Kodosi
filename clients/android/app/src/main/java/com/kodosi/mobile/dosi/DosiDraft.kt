package com.kodosi.mobile.dosi

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.chat.DraftAttachment
import com.kodosi.mobile.chat.DraftAttachments
import com.kodosi.mobile.runtime.RuntimeFailure
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch

internal class DosiDraft(val scope: CoroutineScope) {
    val words = TextFieldState()
    private var submitted by mutableStateOf<DraftAttachments?>(null)
    val sending get() = submitted != null
    var failure by mutableStateOf<String?>(null)
        private set
    var attachments by mutableStateOf(newAttachments())
        private set

    private fun newAttachments() = DraftAttachments({ sending }) { failure = null }

    fun retireAttachments() {
        val old = attachments
        attachments = newAttachments()
        failure = null
        scope.launch(start = CoroutineStart.UNDISPATCHED) { old.retire(old === submitted) }
    }

    fun submit(send: suspend (String, List<DraftAttachment>) -> Unit) {
        val text = words.text.toString()
        val batch = attachments
        val sent = batch.items
        if (sending || batch.preparing > 0 || (text.isBlank() && sent.isEmpty())) return
        submitted = batch
        failure = null
        batch.refusal = null
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                send(text, sent)
                if (batch === attachments && words.text.toString() == text) words.clearText()
                batch.discard(sent)
            } catch (error: RuntimeFailure) {
                if (batch === attachments) failure = error.localizedMessage
            } finally {
                if (batch !== attachments) batch.discard(batch.items)
                submitted = null
            }
        }
    }
}
