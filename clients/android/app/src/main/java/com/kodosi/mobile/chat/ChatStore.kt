package com.kodosi.mobile.chat

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.canvas.DocumentLink
import com.kodosi.mobile.canvas.DocumentLinks
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.serialization.json.JsonObject

/** The chats of the sessions this device lists. A session has one chat, kept while the session is listed. */
class ChatStore(
    private val commands: CommandSink,
    private val words: Words,
    internal val links: DocumentLinks,
    private val scope: CoroutineScope
) {
    private val chats = mutableMapOf<String, SessionChat>()
    internal var pictures = ChatPictureCache()
        private set
    internal var prose by mutableStateOf(ChatProseCache())
        private set
    private val pictureRequests = Semaphore(PICTURE_REQUESTS)

    var unreadableChatFrame: (String) -> Unit = {}

    internal val unavailable get() = words.unavailable

    fun chat(session: String): SessionChat =
        chats.getOrPut(session) { SessionChat(this, session, scope) { unreadableChatFrame(it) } }

    /** Forgets the chats of sessions that are no longer listed. */
    fun keep(sessions: Set<String>) {
        chats.entries.removeAll { (session, chat) -> (session !in sessions).also { gone -> if (gone) chat.close() } }
    }

    fun reset() {
        keep(emptySet())
        // Retiring the caches also isolates in-flight decodes from the next account.
        pictures = ChatPictureCache()
        prose = ChatProseCache()
    }

    internal fun link(session: String, key: String): DocumentLink = links.link(session, key)

    internal fun releaseIdleHistory() {
        chats.values.forEach(SessionChat::releaseIdleHistory)
    }

    internal suspend fun draft(session: String, key: String): JsonObject? =
        commands.request("chat.draft", fields("sessionId" to session, "key" to key))["draft"] as? JsonObject

    internal fun saveDraft(session: String, key: String, text: String, literal: Boolean) {
        commands.send(
            "chat.saveDraft",
            fields("sessionId" to session, "key" to key, "draft" to fields("text" to text, "literal" to literal))
        )
    }

    internal fun acknowledgeDraft(session: String, key: String, text: String, literal: Boolean) {
        commands.send(
            "chat.saveDraft",
            fields(
                "sessionId" to session,
                "key" to key,
                "draft" to fields("text" to ""),
                "expected" to fields("text" to text, "literal" to literal)
            )
        )
    }

    internal fun appendDraft(session: String, key: String, words: String) {
        commands.send("chat.appendDraft", fields("sessionId" to session, "key" to key, "text" to words))
    }

    suspend fun sendMessage(
        pipe: String,
        destination: String,
        id: String,
        text: String,
        pictures: List<File>,
        files: List<File>,
        promptFor: Pair<String, String>? = null,
        literal: Boolean = false
    ) {
        val payload = buildList<Pair<String, Any?>> {
            add("pipe" to pipe)
            add("destination" to destination)
            add("messageId" to id)
            add("text" to text)
            add("pictures" to pictures.map(File::getAbsolutePath))
            add("files" to files.map(File::getAbsolutePath))
            if (literal) add("literal" to true)
            if (promptFor != null) {
                add("promptFor" to fields("agent" to promptFor.first, "incarnationId" to promptFor.second))
            }
        }
        commands.request("chat.send", fields(*payload.toTypedArray()))
    }

    suspend fun picture(pipe: String, name: String, small: Boolean): File = pictureRequests.withPermit {
        val answer = commands.request("chat.picture", fields("pipe" to pipe, "name" to name, "small" to small))
        File(answer.string("file") ?: throw RuntimeFailure(words.didNotWork))
    }

    private companion object {
        const val PICTURE_REQUESTS = 4
    }
}
