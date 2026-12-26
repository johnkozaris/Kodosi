package com.kodosi.mobile.chat

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf

internal data class ChatTarget(val destination: String, val question: ChatAsk? = null, val draftKey: String? = null)

internal data class ChatReply(
    val ask: ChatAsk,
    val field: TextFieldState = TextFieldState(),
    val form: QuestionDraft? = (ask.body as? AskBody.Question)?.let { QuestionDraft(it.questions) },
    val submitted: String = "",
    val state: State = State.EDITING,
    /** The person turned to the question from a message that they had begun. */
    val turnedTo: Boolean = false
) {
    enum class State { EDITING, SENT, UNCONFIRMED }

    /** The person answers in words, or is about to. */
    val begun: Boolean get() = turnedTo || this.field.text.isNotBlank()

    val unsent: String? get() = this.field.text.toString().takeIf { it.isNotBlank() && it != submitted }
}

internal data class ChatView(
    val chat: ChatSnapshot? = null,
    val linked: Boolean = false,
    val failure: String? = null,
    val canReopen: Boolean = false,
    val replies: List<ChatReply> = emptyList(),
    /** The conversation of the replies. It outlives the history, which an idle chat lets go. */
    val destination: String? = chat?.destination,
    private val messageBegun: () -> Boolean = { false }
) {
    val state: ChatState get() = chat?.state ?: ChatState.AWAY
    val items: List<ChatItem> get() = chat?.items.orEmpty()
    val queued: List<ChatQueued> get() = chat?.queued.orEmpty()
    val tasks: List<ChatTask> get() = chat?.tasks.orEmpty()
    val helpers: List<ChatHelper> get() = chat?.helpers.orEmpty()
    val commands: List<ChatCommand> get() = chat?.commands.orEmpty()
    val settings: List<ChatSetting> get() = chat?.settings.orEmpty()
    val offersSettings: Boolean get() = commands.any { it.opens == ChatControl.SETTINGS }
    val peers: List<ChatPeer> get() = chat?.peers.orEmpty()
    val facts: ChatFacts get() = chat?.facts ?: ChatFacts()
    val now: ChatNow? get() = chat?.now

    val reply: ChatReply? = replies.firstOrNull { it.state != ChatReply.State.SENT }
    val question: ChatAsk? get() = reply?.ask

    /**
     * The answer that the box takes. A message that is begun keeps the box when a question comes, because its words would
     * answer it. The box turns to the question when the message is sent or given up, or when the person wants to answer in
     * words.
     */
    val answering: ChatReply? by derivedStateOf { reply?.takeIf { it.begun || !messageBegun() } }

    /** A message has the box while the agent asks something that takes words. */
    val canTurnToQuestion: Boolean
        get() = answering == null && question != null && question?.body != AskBody.Terminal
    val target: ChatTarget? get() = chat?.let { ChatTarget(it.destination, answering?.ask, it.facts.draftKey) }
    val working: Boolean get() = state == ChatState.WORKING || state == ChatState.ASKING

    /** The chat takes what a person does now: it is connected, and an agent runs in the session. */
    val canWrite: Boolean get() = linked && state != ChatState.AWAY

    /** The message box is open. Its words stay on this device until sent, so it does not need the connection. */
    val canCompose: Boolean get() = state != ChatState.AWAY && answering?.ask?.body != AskBody.Terminal

    /** The box takes a message. While the agent asks something, a message waits for it behind the question. */
    val canWriteMessage: Boolean get() = canWrite && answering == null
    internal val messageDestination: String? get() = chat?.destination?.takeIf { canWrite }

    fun item(id: String): ChatItem? = chat?.items?.lastOrNull { it.id == id }

    fun control(draft: String): ChatControl? {
        if (answering != null) return null
        val text = draft.trim()
        if (!text.startsWith("/")) return null
        val name = text.drop(1)
        return commands.firstOrNull { it.name == name }?.opens
    }
}

@Stable
internal class QuestionDraft(val questions: List<ChatQuestion>) {
    private val chosen = mutableStateMapOf<Int, List<Int>>()

    /** The places of the options that are chosen, for each question. */
    val picked: Map<Int, List<Int>> = chosen
    val direct = questions.size == 1 && !questions[0].multiple && !questions[0].optional
    val fields = questions.map { if (!direct && it.options.isEmpty()) TextFieldState() else null }

    val complete: Boolean
        get() = questions.indices.all { index ->
            questions[index].optional || (fields[index]?.text?.isNotBlank() ?: !picked[index].isNullOrEmpty())
        }

    fun pick(index: Int, option: Int) {
        val now = chosen[index].orEmpty()
        val question = questions[index]
        chosen[index] = when {
            option in now && (question.optional || question.multiple) -> now - option
            question.multiple -> now + option
            else -> listOf(option)
        }
    }

    fun answers(): ChatAnswer.Answers = ChatAnswer.Answers(
        questions.indices.map { index ->
            fields[index]?.let { listOf(ChatPick.Words(it.text.toString().trim())) }
                ?: picked[index].orEmpty().map { ChatPick.Option(it) }
        }
    )
}
