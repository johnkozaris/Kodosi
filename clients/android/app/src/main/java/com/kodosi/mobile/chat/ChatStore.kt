package com.kodosi.mobile.chat

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.chat.draft.MessageWords
import com.kodosi.mobile.chat.pictures.ChatPictureCache
import com.kodosi.mobile.chat.prose.ChatProseCache
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.PipeLinks
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.RuntimeSession
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit

/** The chats of the sessions this device lists. A session has one chat, kept while the session is listed. */
class ChatStore(
    private val commands: CommandSink,
    private val words: Words,
    internal val links: PipeLinks,
    private val scope: CoroutineScope
) {
    private val chats = mutableMapOf<String, SessionChat>()
    internal var pictures = ChatPictureCache()
        private set
    internal var prose by mutableStateOf(ChatProseCache())
        private set
    private val pictureRequests = Semaphore(PICTURE_REQUESTS)

    internal val unavailable get() = words.unavailable

    fun chat(session: String): SessionChat = chats.getOrPut(session) { SessionChat(this, session, scope, commands) }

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

    internal fun releaseIdleHistory() {
        chats.values.forEach(SessionChat::releaseIdleHistory)
    }

    /** [conversation] names whose unsent words these are. */
    internal suspend fun sendMessage(
        pipe: String,
        destination: String,
        conversation: String?,
        message: MessageWords,
        pictures: List<File>,
        files: List<File>
    ) {
        commands.request(
            "chat.send",
            fields(
                "pipe" to pipe,
                "destination" to destination,
                "conversation" to conversation,
                "draft" to message.json,
                "pictures" to pictures.map(File::getAbsolutePath),
                "files" to files.map(File::getAbsolutePath)
            )
        )
    }

    /** Gives these words to this agent, in this run of the session and nowhere else. */
    suspend fun prompt(session: RuntimeSession, words: String) {
        commands.request(
            "chat.prompt",
            fields(
                "sessionId" to session.id,
                "incarnationId" to session.incarnationId,
                "agent" to session.agent.name.lowercase(),
                "text" to words
            )
        )
    }

    suspend fun picture(pipe: String, name: String, small: Boolean): File = pictureRequests.withPermit {
        val answer = commands.request("chat.picture", fields("pipe" to pipe, "name" to name, "small" to small))
        File(answer.string("file") ?: throw RuntimeFailure(words.didNotWork))
    }

    private companion object {
        const val PICTURE_REQUESTS = 4
    }
}
