package com.kodosi.mobile.chat

import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.runtime.NotSent
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.ui.dropSent
import kotlinx.coroutines.CoroutineScope
import kotlinx.serialization.Serializable

/**
 * The message of one chat. It follows its conversation and comes back after the app was closed. A second try keeps
 * the ID of the first, so a message whose answer got lost cannot arrive twice.
 */
@Stable
internal class ChatDraft(
    private val store: ChatStore,
    private val session: String,
    scope: CoroutineScope,
    private val destination: () -> String?
) : MessageDraft(scope) {
    @Serializable
    internal data class Attempt(
        val id: String,
        val words: String,
        val files: List<String>,
        val literal: Boolean = false
    )

    @Serializable
    internal data class Saved(
        val session: String,
        val destination: String,
        val draftKey: String?,
        val attempt: Attempt?,
        val missingFiles: List<String> = emptyList()
    )

    private var attempt: Attempt? = null
    private var pendingRestore: Saved? = null
    private var restored = false

    /** The conversation that the message belongs to, once the provider named it. */
    var key: String? = null
        private set

    /** What this phone kept for the conversation that the next frame names. */
    var stored: StoredDraft? = null
    private var savedText = ""
    private var expectedFiles by mutableStateOf(emptyList<String>())
    private var literalText by mutableStateOf<String?>(null)

    /** Whether words with a slash were put here and not typed. They are no command then. */
    val literal: Boolean get() = literalText != null && words.text.toString().trim() == literalText

    val missingFiles: List<String>
        get() {
            if (expectedFiles.isEmpty()) return emptyList()
            val missing = expectedFiles.toMutableList()
            for (item in attachments.items) missing.remove(item.name)
            return missing
        }

    override val ready: Boolean get() = super.ready && missingFiles.isEmpty()

    override val begun: Boolean get() = super.begun || attempt != null

    fun removeMissingFiles() {
        expectedFiles = emptyList()
        attempt = null
    }

    fun changed(text: String) {
        if (literalText != null && text.trim() != literalText) literalText = null
        if (text != savedText) {
            pendingRestore = null
            savedText = text
            key?.let { store.saveDraft(session, it, text, literal) }
        }
        val previous = attempt ?: return
        if (!sending && text.trim() != previous.words) {
            attempt = null
            failure = null
        }
    }

    override fun filesChanged() {
        super.filesChanged()
        pendingRestore = null
        attempt = null
        if (missingFiles.isEmpty()) expectedFiles = emptyList()
    }

    override fun replaceAttachments() {
        super.replaceAttachments()
        expectedFiles = emptyList()
        attempt = null
    }

    fun saved(): Saved? {
        pendingRestore?.let { return it }
        val destination = destination() ?: return null
        if (attempt == null && expectedFiles.isEmpty()) return null
        return Saved(session, destination, key, attempt, expectedFiles)
    }

    fun restore(saved: Saved?, chat: ChatSnapshot?) {
        if (restored) return
        restored = true
        if (saved == null || saved.session != session) return
        pendingRestore = saved
        chat?.let(::resume)
    }

    fun resume(chat: ChatSnapshot) {
        val saved = pendingRestore ?: return
        // A provider can publish the conversation key after the first snapshot.
        if (saved.draftKey != null && chat.facts.draftKey == null) return
        val matches = saved.draftKey?.let { it == chat.facts.draftKey } ?: (saved.destination == chat.destination)
        pendingRestore = null
        if (!matches || begun || words.text.toString() != savedText) return
        val retry = saved.attempt
        if (retry != null) {
            if (words.text.isEmpty()) {
                words.setTextAndPlaceCursorAtEnd(retry.words)
                literalText = retry.words.takeIf { retry.literal }
            } else if (savedText.trim() != retry.words || literal != retry.literal) {
                return
            }
            attempt = retry
        }
        // SentFiles clears its private staging area at process start. Never reopen saved paths.
        expectedFiles = retry?.files ?: saved.missingFiles
    }

    fun holds(target: ChatTarget): Boolean =
        if (target.draftKey != null) target.draftKey == key else target.destination == destination()

    fun append(added: String) {
        if (added.isEmpty()) return
        words.setTextAndPlaceCursorAtEnd(joinedWords(words.text.toString(), added))
        keepLiteral()
    }

    private fun keepLiteral() {
        literalText = words.text.toString().trim().takeIf { it.startsWith("/") }
    }

    private fun clear() {
        savedText = ""
        literalText = null
        words.clearText()
    }

    fun close() {
        pendingRestore = null
        clear()
        replaceAttachments()
    }

    fun follow(next: String?) {
        if (next == key) return
        // The text observer may not have run before the conversation changed.
        changed(words.text.toString())
        if (key != null) {
            clear()
            replaceAttachments()
        }
        key = next
        val kept = stored?.takeIf { it.key == next }?.draft
        stored = null
        if (next == null) return
        savedText = kept?.text.orEmpty()
        if (savedText.isNotEmpty()) {
            // What was begun before the chat knew its conversation joins the unsent message of that conversation.
            val typed = words.text.toString()
            words.setTextAndPlaceCursorAtEnd(savedText)
            literalText = savedText.trim().takeIf { kept?.literal == true }
            append(typed)
        }
        changed(words.text.toString())
    }

    suspend fun send(target: ChatTarget, work: suspend (Attempt, List<DraftAttachment>) -> Unit): Boolean {
        val text = words.text.toString().trim()
        val files = attachments.items.map { it.name }
        val asIs = literal
        val message = attempt?.takeIf { it.words == text && it.files == files }
            ?: Attempt(UuidV7.generate(), text, files, asIs && text.startsWith("/"))
        pendingRestore = null
        attempt = message
        return send(
            went = { typed, here ->
                if (!here || !holds(target)) {
                    forget(target.draftKey, typed, asIs)
                } else if (words.dropSent(typed)) {
                    keepLiteral()
                }
            },
            failed = { error, here ->
                if (here && holds(target)) {
                    if (words.text.toString().trim() != message.words) {
                        attempt = null
                    } else if (error is NotSent) {
                        attempt = message.copy(id = UuidV7.generate())
                    }
                    failure = error.message
                } else if (target.draftKey == null && key == null) {
                    failure = error.message
                }
            }
        ) { _, attached -> work(message, attached) }
    }

    /** A message of an earlier conversation arrived. That conversation can be open again, with the message in the box. */
    private fun forget(of: String?, submitted: String, literal: Boolean) {
        if (of == null) return
        store.acknowledgeDraft(session, of, submitted, literal)
        if (of == key && words.text.toString() == submitted && this.literal == literal) clear()
    }
}
