package com.kodosi.mobile.chat

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.mutableStateMapOf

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
    val offersSettings: Boolean get() = commands.any { it.opens == ChatControl.SETTINGS }
    val peers: List<ChatPeer> get() = chat?.peers.orEmpty()
    val facts: ChatFacts get() = chat?.facts ?: ChatFacts()
    val now: ChatNow? get() = chat?.now

    val reply: ChatReply? = replies.firstOrNull { it.state != ChatReply.State.SENT }
    val question: ChatAsk? get() = reply?.ask
    val target: ChatTarget? get() = chat?.let { ChatTarget(it.destination, question, it.facts.draftKey) }
    val working: Boolean get() = state == ChatState.WORKING || state == ChatState.ASKING

    /** The chat takes what a person does now: it is connected, and an agent runs in the session. */
    val canWrite: Boolean get() = linked && state != ChatState.AWAY

    /** The message box is open. Its words stay on this device until sent, so it does not need the connection. */
    val canCompose: Boolean get() = state != ChatState.AWAY && question?.body != AskBody.Terminal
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
