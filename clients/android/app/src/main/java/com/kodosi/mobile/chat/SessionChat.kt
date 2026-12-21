package com.kodosi.mobile.chat

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.graphics.ImageBitmap
import com.kodosi.mobile.canvas.DocumentLink
import com.kodosi.mobile.runtime.Refused
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.string
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

internal data class ChatTarget(val destination: String, val question: ChatAsk? = null, val draftKey: String? = null)

internal data class ChatReply(
    val ask: ChatAsk,
    val field: TextFieldState = TextFieldState(),
    val form: QuestionDraft? = (ask.body as? AskBody.Question)?.let { QuestionDraft(it.questions) },
    val submitted: String = "",
    val state: State = State.EDITING
) {
    enum class State { EDITING, SENT, UNCONFIRMED }

    val unsent: String? get() = this.field.text.toString().takeIf { it.isNotBlank() && it != submitted }
}

internal data class ChatView(
    val chat: ChatSnapshot? = null,
    val linked: Boolean = false,
    val failure: String? = null,
    val canReopen: Boolean = false,
    val replies: List<ChatReply> = emptyList(),
    /** The conversation of the replies. It outlives the history, which an idle chat lets go. */
    val destination: String? = chat?.destination
) {
    val state: ChatState get() = chat?.state ?: ChatState.AWAY
    val items: List<ChatItem> get() = chat?.items.orEmpty()
    val queued: List<ChatQueued> get() = chat?.queued.orEmpty()
    val tasks: List<ChatTask> get() = chat?.tasks.orEmpty()
    val helpers: List<ChatHelper> get() = chat?.helpers.orEmpty()
    val commands: List<ChatCommand> get() = chat?.commands.orEmpty()
    val settings: List<ChatSetting> get() = chat?.settings.orEmpty()
    val peers: List<ChatPeer> get() = chat?.peers.orEmpty()
    val facts: ChatFacts get() = chat?.facts ?: ChatFacts()
    val now: ChatNow? get() = chat?.now

    val reply: ChatReply? = replies.firstOrNull { it.state != ChatReply.State.SENT }
    val question: ChatAsk? get() = reply?.ask
    val target: ChatTarget? get() = chat?.let { ChatTarget(it.destination, question, it.facts.draftKey) }
    val working: Boolean get() = state == ChatState.WORKING || state == ChatState.ASKING
    val canWrite: Boolean get() = linked && state != ChatState.AWAY
    val canCompose: Boolean get() = canWrite && question?.body != AskBody.Terminal
    val canWriteMessage: Boolean get() = canWrite && question == null
    internal val messageDestination: String? get() = chat?.destination?.takeIf { canWriteMessage }

    fun item(id: String): ChatItem? = chat?.items?.lastOrNull { it.id == id }

    fun control(draft: String): ChatControl? {
        if (question != null) return null
        val text = draft.trim()
        if (!text.startsWith("/")) return null
        val name = text.drop(1)
        return commands.firstOrNull { it.name == name }?.opens
    }
}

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

@Stable
internal class QuestionDraft(val questions: List<ChatQuestion>) {
    val picked = mutableStateMapOf<Int, List<String>>()
    val direct = questions.size == 1 && !questions[0].multiple && !questions[0].optional
    val fields = questions.map { if (!direct && it.options.isEmpty()) TextFieldState() else null }

    val complete: Boolean
        get() = questions.indices.all { index ->
            questions[index].optional || (fields[index]?.text?.isNotBlank() ?: !picked[index].isNullOrEmpty())
        }

    fun answers(): ChatAnswer.Answers = ChatAnswer.Answers(
        questions.indices.map { index ->
            fields[index]?.let { listOf(it.text.toString().trim()) } ?: picked[index].orEmpty()
        }
    )
}

class SessionChat internal constructor(
    private val store: ChatStore,
    val session: String,
    private val parent: CoroutineScope,
    private val unreadable: (String) -> Unit
) {
    internal val view: StateFlow<ChatView>
        field = MutableStateFlow(ChatView())

    private var revision = 0L
    private val writings = HashMap<String, ChatWriting>()

    fun writing(id: String): ChatWriting? = writings[id]

    internal val scope = CoroutineScope(parent.coroutineContext + SupervisorJob(parent.coroutineContext[Job]))
    internal val draft = TextFieldState()

    internal fun field(current: ChatView = view.value): TextFieldState =
        current.reply?.takeUnless { it.ask.body == AskBody.Terminal }?.field ?: draft

    internal val submitted: SharedFlow<String>
        field = MutableSharedFlow<String>(extraBufferCapacity = 1)

    @Serializable
    internal data class Attempt(
        val id: String,
        val words: String,
        val files: List<String>,
        val literal: Boolean = false
    )

    @Serializable
    internal data class SavedMessage(
        val session: String,
        val destination: String,
        val draftKey: String?,
        val attempt: Attempt?,
        val missingFiles: List<String> = emptyList()
    )

    private var attempt: Attempt? = null
    private var pendingRestore: SavedMessage? = null
    private var restored = false
    private var draftKey: String? = null
    private var readingDraft: Job? = null
    private var draftFallback: String? = null
    private var draftReadFailed = false
    private var savedText = ""
    private var expectedFiles by mutableStateOf(emptyList<String>())
    private var literalText by mutableStateOf<String?>(null)

    internal val literalDraft: Boolean get() = literalText != null && draft.text.toString().trim() == literalText

    internal val missingFiles: List<String>
        get() {
            if (expectedFiles.isEmpty()) return emptyList()
            val missing = expectedFiles.toMutableList()
            for (item in attachments.items) missing.remove(item.name)
            return missing
        }

    internal fun removeMissingFiles() {
        expectedFiles = emptyList()
        attempt = null
    }

    private fun draftChanged(text: String) {
        if (literalText != null && text.trim() != literalText) literalText = null
        if (text != savedText) {
            pendingRestore = null
            readingDraft?.cancel()
            val held = draftFallback
            draftFallback = null
            draftReadFailed = false
            savedText = text
            draftKey?.let { store.saveDraft(session, it, text, literalDraft) }
            // The message changed before its stored draft came. The words that waited for it join now.
            held?.let(::appendWords)
        }
        val previous = attempt ?: return
        if (!sending.value && text.trim() != previous.words) {
            attempt = null
            unsent.value = null
        }
    }

    internal fun savedMessage(): SavedMessage? {
        if (!scope.isActive) return null
        pendingRestore?.let { return it }
        val destination = view.value.destination ?: return null
        if (attempt == null && expectedFiles.isEmpty()) return null
        return SavedMessage(session, destination, draftKey, attempt, expectedFiles)
    }

    internal fun restore(saved: SavedMessage?) {
        if (restored || !scope.isActive) return
        restored = true
        if (saved == null || saved.session != session) return
        pendingRestore = saved
        if (!awaitsSnapshot && view.value.linked) view.value.chat?.let(::restoreMessage)
    }

    private fun restoreMessage(chat: ChatSnapshot) {
        val saved = pendingRestore ?: return
        // A provider can publish the conversation key after the first snapshot.
        if (saved.draftKey != null && chat.facts.draftKey == null) return
        val matches = saved.draftKey?.let { it == chat.facts.draftKey } ?: (saved.destination == chat.destination)
        // A stored draft may already contain edits made after Android saved this screen.
        if (matches && readingDraft?.isActive == true) return
        pendingRestore = null
        if (!matches || messageBegun || draft.text.toString() != savedText) return
        val retry = saved.attempt
        if (retry != null) {
            if (draft.text.isEmpty()) {
                draft.setTextAndPlaceCursorAtEnd(retry.words)
                literalText = retry.words.takeIf { retry.literal }
                if (draftReadFailed) savedText = retry.words
            } else if (savedText.trim() != retry.words || literalDraft != retry.literal) {
                return
            }
            attempt = retry
        }
        // SentFiles clears its private staging area at process start. Never reopen saved paths.
        expectedFiles = retry?.files ?: saved.missingFiles
    }

    private fun sameDraft(target: ChatTarget): Boolean =
        if (target.draftKey != null) target.draftKey == draftKey else target.destination == view.value.destination

    internal fun keep(words: String, target: ChatTarget?) {
        if (target == null || words.isEmpty() || !scope.isActive) return
        when {
            !sameDraft(target) -> target.draftKey?.let { store.appendDraft(session, it, words) }

            target.question != null && target == view.value.target -> {
                val input = field()
                input.setTextAndPlaceCursorAtEnd(joinedWords(input.text.toString(), words))
            }

            else -> recoverWords(words)
        }
    }

    private fun appendWords(words: String) {
        if (words.isEmpty()) return
        val next = joinedWords(draft.text.toString(), words)
        draft.setTextAndPlaceCursorAtEnd(next)
        literalText = next.trim().takeIf { it.startsWith("/") }
    }

    internal var focusDraft by mutableStateOf(false)

    fun write(words: String) {
        if (words.isEmpty() || !scope.isActive) return
        appendWords(words)
        focusDraft = view.value.question == null
    }

    internal var attachments by mutableStateOf(newAttachments())
        private set
    private var sendingDraft: DraftAttachments? = null

    private fun newAttachments() = DraftAttachments({ sending.value }) {
        pendingRestore = null
        attempt = null
        unsent.value = null
        if (missingFiles.isEmpty()) expectedFiles = emptyList()
    }

    private fun replaceAttachments() {
        val old = attachments
        attachments = newAttachments()
        expectedFiles = emptyList()
        attempt = null
        unsent.value = null
        parent.launch(start = CoroutineStart.UNDISPATCHED) { old.retire(old === sendingDraft) }
    }

    val sending: StateFlow<Boolean>
        field = MutableStateFlow(false)

    val unsent: StateFlow<String?>
        field = MutableStateFlow(null)

    private var link: DocumentLink? = null
    private var opening: Job? = null
    private var watchers = 0

    private var awaitsSnapshot = true

    private val openings = MutableStateFlow(0)

    init {
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            snapshotFlow { draft.text.toString() }.collect(::draftChanged)
        }
    }

    private val messageBegun: Boolean
        get() = sendingDraft === attachments || attachments.items.isNotEmpty() ||
            attachments.preparing > 0 || attempt != null

    private fun clearDraft() {
        savedText = ""
        literalText = null
        draft.clearText()
    }

    private fun followDraft(key: String?, snapshot: Boolean) {
        if (key == draftKey) {
            if (snapshot && key != null && draftReadFailed && draft.text.isEmpty() && !messageBegun) readDraft(key)
            return
        }
        readingDraft?.cancel()
        draftReadFailed = false
        val previous = draftKey
        if (previous != null) {
            // The text observer may not have run before the conversation changed.
            val text = draft.text.toString()
            if (text != savedText) store.saveDraft(session, previous, text, literalDraft)
            draftFallback?.let { store.appendDraft(session, previous, it) }
            draftFallback = null
            draftKey = null
            clearDraft()
            replaceAttachments()
        }
        if (key == null) return
        draftKey = key
        if (draft.text.isNotEmpty()) {
            store.saveDraft(session, key, draft.text.toString(), literalDraft)
            return
        }
        readDraft(key)
    }

    private fun readDraft(key: String) {
        draftReadFailed = false
        readingDraft = scope.launch {
            val value = try {
                store.draft(session, key)
            } catch (_: RuntimeFailure) {
                draftReadFailed = true
                null
            }
            val fallback = draftFallback
            draftFallback = null
            readingDraft = null
            val saved = value?.string("text")
            // The stored draft is shown when nothing was begun here, and also when words are about to be saved over it.
            if (saved != null && draftKey == key && draft.text.isEmpty() && (!messageBegun || fallback != null)) {
                savedText = saved
                literalText = saved.trim().takeIf { value.flag("literal") }
                draft.setTextAndPlaceCursorAtEnd(saved)
            }
            if (fallback != null) recoverWords(fallback)
            if (!awaitsSnapshot && view.value.linked) view.value.chat?.let(::restoreMessage)
        }
    }

    private fun acknowledgeDraft(key: String?, submitted: String, literal: Boolean) {
        if (key == null) return
        store.acknowledgeDraft(session, key, submitted, literal)
        if (key != draftKey) return
        if (readingDraft?.isActive == true) {
            readingDraft?.cancel()
            readDraft(key)
        } else if (draft.text.toString() == submitted && literalDraft == literal) {
            clearDraft()
        }
    }

    private fun recoverWords(words: String) {
        if (readingDraft?.isActive == true) {
            draftFallback = joinedWords(draftFallback.orEmpty(), words)
        } else {
            appendWords(words)
            // Do not let the text observer overwrite a draft we couldn't read.
            if (draftReadFailed) savedText = draft.text.toString()
        }
    }

    suspend fun watch() {
        if (!scope.isActive) return
        watchers++
        try {
            while (true) {
                if (link == null) connect()
                val generation = openings.value
                openings.first { it != generation && link == null && view.value.failure == null }
            }
        } finally {
            release()
        }
    }

    internal fun close() {
        scope.cancel()
        disconnect()
        pendingRestore = null
        clearDraft()
        view.value = ChatView()
        replaceAttachments()
    }

    private fun release() {
        watchers--
        if (watchers == 0) disconnect()
    }

    internal fun releaseIdleHistory() {
        if (watchers != 0) return
        val previous = view.value
        if (previous.chat == null) return
        awaitsSnapshot = true
        writings.clear()
        view.value = previous.copy(chat = null, linked = false)
    }

    private fun disconnect() {
        link?.close()
        link = null
        opening?.cancel()
        opening = null
        view.update { it.copy(linked = false) }
    }

    internal fun reopen() {
        if (watchers > 0 && link == null && view.value.canReopen && scope.isActive) connect()
    }

    private fun connect() {
        view.update { it.copy(failure = null, canReopen = false) }
        val next = store.link(session, KEY)
        link = next
        next.onFrame = { if (link === next) receive(it) }
        next.onNews = news@{ news ->
            if (link !== next) return@news
            when (news) {
                DocumentLink.News.Open -> {
                    awaitsSnapshot = true
                    view.update { it.copy(linked = false) }
                }

                is DocumentLink.News.Lost -> view.update { it.copy(linked = false, failure = news.reason) }

                DocumentLink.News.Closed -> {
                    val linked = view.value.linked
                    disconnect()
                    if (linked) {
                        openings.update { it + 1 }
                    } else {
                        view.update { it.copy(failure = it.failure ?: store.unavailable, canReopen = true) }
                    }
                }
            }
        }
        opening = scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                next.open()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                if (link !== next) return@launch
                link = null
                next.close()
                view.update {
                    it.copy(linked = false, failure = failure.message ?: store.unavailable, canReopen = true)
                }
                openings.update { it + 1 }
            }
        }
    }

    suspend fun sendStandalone(text: String, promptFor: Pair<String, String>): Boolean {
        val words = text.trim()
        if (!scope.isActive || words.isEmpty()) return false
        watchers += 1
        try {
            if (link == null) connect()
            withTimeoutOrNull(8_000L) {
                view.first { (it.linked && it.facts.agent != null) || it.failure != null || link == null }
            }
            val current = view.value
            val pipe = link?.pipe ?: return false
            val destination = current.messageDestination ?: return false
            // A message on its way goes first, as on the Mac.
            if (current.facts.agent != promptFor.first || sending.value) return false
            store.sendMessage(pipe, destination, UuidV7.generate(), words, emptyList(), emptyList(), promptFor)
            return true
        } catch (_: RuntimeFailure) {
            return false
        } finally {
            release()
        }
    }

    internal suspend fun sendShared(destination: String, text: String, pictures: List<File>, files: List<File>) {
        val pipe = link?.pipe
        if (pipe == null || !scope.isActive || sending.value || view.value.messageDestination != destination) {
            throw Refused(store.unavailable)
        }
        watchers++
        sending.value = true
        try {
            store.sendMessage(pipe, destination, UuidV7.generate(), text, pictures, files, literal = true)
            submitted.tryEmit(destination)
        } finally {
            sending.value = false
            release()
        }
    }

    internal fun submit(target: ChatTarget?): Boolean {
        val current = view.value
        if (!scope.isActive || sending.value || !current.canCompose ||
            target == null || target != current.target
        ) {
            return false
        }
        val destination = target.destination
        val typed = field(current).text.toString()
        val words = typed.trim()
        val question = target.question
        if (question != null) {
            if (words.isEmpty() || !answer(question, ChatAnswer.Deny(words))) return false
            submitted.tryEmit(destination)
            return true
        }
        val batch = attachments
        val submittedLiteral = literalDraft
        val sent = batch.items
        val pipe = link?.pipe ?: return false
        if ((words.isEmpty() && sent.isEmpty()) || attachments.preparing > 0 || missingFiles.isNotEmpty()) return false
        val files = sent.map { it.name }
        val message = attempt?.takeIf { it.words == words && it.files == files }
            ?: Attempt(UuidV7.generate(), words, files, literalDraft && words.startsWith("/"))
        pendingRestore = null
        attempt = message
        sendingDraft = batch
        sending.value = true
        unsent.value = null
        watchers++
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                store.sendMessage(
                    pipe,
                    destination,
                    message.id,
                    words,
                    sent.filterIsInstance<DraftPicture>().map { it.file },
                    sent.filterIsInstance<DraftFile>().map { it.file },
                    literal = message.literal
                )
                val currentText = draft.text
                if (batch !== attachments || !sameDraft(target)) {
                    acknowledgeDraft(target.draftKey, typed, submittedLiteral)
                } else if (typed.isNotEmpty() && currentText.startsWith(typed)) {
                    val space = currentText.getOrNull(typed.length) == ' ' &&
                        currentText.getOrNull(typed.length + 1)?.isWhitespace() != true
                    draft.edit { replace(0, if (space) typed.length + 1 else typed.length, "") }
                }
                batch.discard(sent)
                submitted.tryEmit(destination)
            } catch (failure: RuntimeFailure) {
                if (batch !== attachments || !sameDraft(target)) {
                    if (target.draftKey == null && draftKey == null) unsent.value = failure.message
                    return@launch
                }
                if (draft.text.toString().trim() != message.words) {
                    attempt = null
                } else if (failure is Refused) {
                    attempt = message.copy(id = UuidV7.generate())
                }
                unsent.value = failure.message
            } finally {
                if (batch !== attachments) batch.discard(batch.items)
                sendingDraft = null
                sending.value = false
                release()
            }
        }
        return true
    }

    internal suspend fun pictureFile(name: String, small: Boolean): File {
        val pipe = view.mapNotNull { if (it.linked) link?.pipe else null }.first()
        return store.picture(pipe, name, small)
    }

    internal fun picture(key: PictureKey): Flow<ImageBitmap?> = flow {
        while (true) {
            view.first { it.linked }
            val opened = openings.value
            val image = try {
                store.pictures.image(key) { pictureFile(key.name, key.small) }
            } catch (_: RuntimeFailure) {
                null
            } catch (_: IOException) {
                null
            }
            emit(image)
            if (image != null) return@flow
            openings.first { it > opened }
        }
    }

    internal fun keptPicture(key: PictureKey): ImageBitmap? = store.pictures.kept(key)

    fun answer(ask: ChatAsk, answer: ChatAnswer): Boolean {
        val current = view.value
        if (!current.canCompose || current.question != ask) return false
        val sent = request(ChatRequest.Answer(ask.id, answer))
        val words = (answer as? ChatAnswer.Deny)?.text.orEmpty()
        val replies = current.replies.map { reply ->
            when {
                reply !== current.reply -> reply

                !sent -> reply.copy(state = ChatReply.State.UNCONFIRMED)

                // Only a denial carries the typed words. With any other answer they stay, for the message.
                words.isEmpty() -> reply.copy(submitted = "", state = ChatReply.State.SENT)

                else -> reply.copy(field = TextFieldState(words), submitted = words, state = ChatReply.State.SENT)
            }
        }
        view.update { it.copy(replies = replies) }
        return sent
    }

    fun handOff(peer: ChatPeer): Boolean {
        val shown = view.value
        return shown.canWrite && peer in shown.peers && request(ChatRequest.HandOff(peer.terminal))
    }

    fun unqueue(queued: ChatQueued) {
        request(ChatRequest.Unqueue(queued.id))
    }

    fun stop() {
        if (view.value.working) request(ChatRequest.Stop)
    }

    fun askSettings() {
        if (view.value.canWrite) request(ChatRequest.Settings)
    }

    fun set(setting: ChatSetting, value: String) {
        val shown = view.value
        if (!shown.canWrite || setting.locked || setting !in shown.settings) return
        if (!request(ChatRequest.Set(setting.key, value))) return
        view.update { current ->
            val chat = current.chat ?: return@update current
            current.copy(
                chat = chat.copy(
                    settings = chat.settings.map {
                        if (it.key == setting.key) it.copy(value = value, refusal = null) else it
                    }
                )
            )
        }
    }

    private fun request(request: ChatRequest): Boolean {
        val shown = view.value
        val destination = shown.chat?.destination ?: return false
        if (!shown.linked) return false
        val frame = request.json(destination, revision).toString().encodeToByteArray()
        if (link?.send(frame) == true) return true
        awaitsSnapshot = true
        view.update { it.copy(linked = false) }
        return false
    }

    internal fun receive(bytes: ByteArray) {
        val frame = try {
            val read = RuntimeJson.decodeFromString(ChatFrame.serializer(), bytes.decodeToString())
            require(
                if (read.answerRejected == null) {
                    (read.snapshot == null) != (read.update == null)
                } else {
                    read.snapshot == null && read.update == null
                }
            ) { "Expected one chat frame" }
            read
        } catch (failure: IllegalArgumentException) {
            unreadable(failure.message.orEmpty())
            if (!awaitsSnapshot) renew()
            return
        }
        frame.answerRejected?.let { id ->
            if (awaitsSnapshot) return
            val current = view.value
            val replies = current.replies.map {
                if (it.ask.id == id && it.state == ChatReply.State.SENT) {
                    it.copy(state = ChatReply.State.UNCONFIRMED)
                } else {
                    it
                }
            }
            view.value = current.copy(replies = replies)
            return
        }
        frame.snapshot?.let { snapshot ->
            awaitsSnapshot = false
            revision = snapshot.revision
            follow(snapshot, snapshot = true)
            updateQuestions(ChatView(chat = snapshot, linked = true), snapshot = true)
            openings.update { it + 1 }
        }
        frame.update?.let { update ->
            val shown = view.value.chat
            if (awaitsSnapshot || shown == null || update.revision <= revision) return
            if (update.revision != revision + 1) {
                renew()
                return
            }
            if (grows(update)) {
                revision = update.revision
                return
            }
            val next = written(shown).applying(update) ?: return renew()
            revision = update.revision
            follow(next)
            val previous = view.value
            if (shown.asks === next.asks && shown.destination == next.destination) {
                view.value = previous.copy(chat = next)
            } else {
                updateQuestions(previous.copy(chat = next))
            }
        }
    }

    private fun grows(update: ChatUpdate): Boolean {
        if (update.outline != null) return false
        for (change in update.changes) {
            if (change !is ChatChange.Writing || writings[change.id]?.text.isNullOrEmpty()) return false
        }
        for (change in update.changes) {
            if (change is ChatChange.Writing) {
                val writing = writings.getValue(change.id)
                if (change.clip == null) writing.append(change.text) else writing.set(change.appendTo(writing.text))
            }
        }
        return true
    }

    private fun written(chat: ChatSnapshot): ChatSnapshot {
        var items: MutableList<ChatItem>? = null
        for ((id, writing) in writings) {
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

    private fun follow(chat: ChatSnapshot, snapshot: Boolean = false) {
        val previous = view.value
        if (previous.destination != chat.destination) {
            // A reset closes the old questions, even if it reopens the same saved conversation.
            if (draftKey != null) {
                previous.replies.forEach { it.unsent?.let(::recoverWords) }
            } else if (previous.destination != null) {
                // Until a provider supplies a key, a retry belongs only to its original destination.
                val awaitingReply = sendingDraft === attachments && chat.facts.draftKey == null
                if (!awaitingReply && attempt?.words == draft.text.toString()) clearDraft()
                replaceAttachments()
            }
            writings.clear()
        }
        followDraft(chat.facts.draftKey, snapshot)
        restoreMessage(chat)
        val live = HashMap<String, String>()
        for (item in chat.items) {
            val words = when (val body = item.body) {
                is ChatBody.Text -> body.text.takeIf { body.live }
                is ChatBody.Reasoning -> body.text.takeIf { body.live }
                is ChatBody.Tool -> body.tool.liveText
                else -> null
            }
            if (words == null) live.remove(item.id) else live[item.id] = words
        }
        writings.keys.retainAll(live.keys)
        for ((id, words) in live) writings.getOrPut(id) { ChatWriting(words) }.set(words)
    }

    private fun renew() {
        awaitsSnapshot = true
        view.update { it.copy(linked = false) }
        link?.renewAfterLoss()
    }

    private fun updateQuestions(next: ChatView, snapshot: Boolean = false) {
        val previous = view.value.takeIf { it.destination == next.chat?.destination }
        val replies = next.chat?.asks.orEmpty().map { ask ->
            val kept = previous?.replies?.firstOrNull { it.ask == ask }
            when {
                kept == null -> ChatReply(ask)
                snapshot && kept.state == ChatReply.State.SENT -> kept.copy(state = ChatReply.State.UNCONFIRMED)
                else -> kept
            }
        }
        // Words under a question that closed were never sent. They become the message.
        previous?.replies?.forEach { reply ->
            if (replies.none { it.ask == reply.ask }) reply.unsent?.let(::recoverWords)
        }
        view.value = next.copy(replies = replies, destination = next.chat?.destination)
    }

    private companion object {
        const val KEY = "chat"
    }
}

private inline fun ChatBody.Tool.editText(edit: (String) -> String): ChatBody.Tool {
    val detail = when (val detail = tool.detail) {
        is ChatToolDetail.Plan -> detail.copy(text = edit(detail.text))
        is ChatToolDetail.Command -> detail.copy(output = edit(detail.output))
        else -> return this
    }
    return copy(tool = tool.copy(detail = detail))
}

private fun ChatChange.Writing.appendTo(previous: String): String {
    val words = previous + text
    val cut = clip ?: return words
    if (cut.head !in 0..words.length || cut.tail !in 0..(words.length - cut.head)) return previous
    return words.take(cut.head) + cut.separator + words.takeLast(cut.tail)
}

internal fun ChatSnapshot.applying(update: ChatUpdate): ChatSnapshot? {
    val items = items.toMutableList()
    var rows = rows
    var destination = destination
    var asks = asks
    var queued = queued
    var tasks = tasks
    var helpers = helpers
    var commands = commands
    var settings = settings
    var peers = peers
    var facts = facts
    var state = state
    var now = now
    for (change in update.changes) {
        when (change) {
            is ChatChange.Insert -> {
                if (change.index !in 0..items.size) return null
                items.addAll(change.index, change.items)
            }

            is ChatChange.Item -> {
                val index = items.indexOfLast { it.id == change.item.id }
                if (index >= 0) items[index] = change.item else items += change.item
            }

            is ChatChange.Text -> {
                val index = items.indexOfLast { it.id == change.id }
                val item = items.getOrNull(index) ?: continue
                val appended = when (val body = item.body) {
                    is ChatBody.Text -> body.copy(text = body.text + change.text)
                    is ChatBody.Reasoning -> body.copy(text = body.text + change.text)
                    else -> continue
                }
                items[index] = item.copy(body = appended)
            }

            is ChatChange.ToolText -> {
                val index = items.indexOfLast { it.id == change.id }
                val item = items.getOrNull(index) ?: continue
                val body = item.body as? ChatBody.Tool ?: continue
                items[index] = item.copy(body = body.editText(change::appendTo))
            }

            is ChatChange.Remove -> items.removeAll { it.id == change.id }

            is ChatChange.Asks -> asks = change.asks

            is ChatChange.Queued -> queued = change.queued

            is ChatChange.Tasks -> tasks = change.tasks

            is ChatChange.Helpers -> helpers = change.helpers

            is ChatChange.Commands -> commands = change.commands

            is ChatChange.Settings -> settings = change.settings

            is ChatChange.Peers -> peers = change.peers

            is ChatChange.Facts -> facts = change.facts

            is ChatChange.State -> {
                state = change.state
                now = change.now
            }

            is ChatChange.Reset -> {
                destination = change.destination
                items.clear()
                rows = emptyList()
                asks = emptyList()
                tasks = emptyList()
                helpers = emptyList()
            }
        }
    }
    update.outline?.let {
        if (it.from !in 0..rows.size) return null
        rows = rows.take(it.from) + it.rows
    }
    return copy(
        destination = destination,
        revision = update.revision,
        state = state,
        now = now,
        facts = facts,
        items = items,
        rows = rows,
        asks = asks,
        queued = queued,
        tasks = tasks,
        helpers = helpers,
        commands = commands,
        settings = settings,
        peers = peers
    )
}

internal sealed interface ChatRequest {
    data class HandOff(val terminal: String) : ChatRequest

    data class Unqueue(val id: String) : ChatRequest

    data class Answer(val ask: String, val answer: ChatAnswer) : ChatRequest

    data object Stop : ChatRequest

    data object Settings : ChatRequest

    data class Set(val key: String, val value: String) : ChatRequest

    fun json(destination: String, revision: Long): JsonObject = when (this) {
        is HandOff -> fields("do" to "handOff", "destination" to destination, "terminal" to terminal)
        is Unqueue -> fields("do" to "unqueue", "id" to id)
        is Answer -> fields("do" to "answer", "ask" to ask, "answer" to answer.json())
        Stop -> fields("do" to "stop", "destination" to destination, "revision" to revision)
        Settings -> fields("do" to "settings", "destination" to destination)
        is Set -> fields("do" to "set", "destination" to destination, "key" to key, "value" to value)
    }
}

sealed interface ChatAnswer {
    data object Allow : ChatAnswer

    data object Always : ChatAnswer

    data class Deny(val text: String?) : ChatAnswer

    data class Answers(val answers: List<List<String>>) : ChatAnswer

    data class Plan(val choice: PlanChoice) : ChatAnswer

    fun json(): JsonObject = when (this) {
        Allow -> fields("kind" to "allow")

        Always -> fields("kind" to "always")

        is Deny -> if (text == null) fields("kind" to "deny") else fields("kind" to "deny", "text" to text)

        is Answers -> fields("kind" to "answers", "answers" to answers)

        is Plan -> fields(
            "kind" to "plan",
            "choice" to RuntimeJson.encodeToJsonElement(PlanChoice.serializer(), choice)
        )
    }
}
