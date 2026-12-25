@file:OptIn(ExperimentalSerializationApi::class)

package com.kodosi.mobile.chat

import com.kodosi.mobile.chat.draft.MessageWords
import com.kodosi.mobile.runtime.fields
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonClassDiscriminator
import kotlinx.serialization.json.JsonObject

@Serializable
internal data class ChatFrame(
    val snapshot: ChatSnapshot? = null,
    val update: ChatUpdate? = null,
    val answerRejected: String? = null,
    val draft: StoredDraft? = null
)

/** The unsent message that this phone keeps for the conversation that the next frame names. */
@Serializable
internal data class StoredDraft(val key: String, val draft: MessageWords)

@Serializable
data class ChatSnapshot(
    val destination: String,
    val revision: Long,
    val state: ChatState,
    val now: ChatNow? = null,
    val facts: ChatFacts,
    val items: List<ChatItem>,
    val rows: List<ChatRowPlan> = emptyList(),
    val asks: List<ChatAsk> = emptyList(),
    val queued: List<ChatQueued> = emptyList(),
    val tasks: List<ChatTask> = emptyList(),
    val helpers: List<ChatHelper> = emptyList(),
    val commands: List<ChatCommand> = emptyList(),
    val settings: List<ChatSetting> = emptyList(),
    val peers: List<ChatPeer> = emptyList()
)

@Serializable
data class ChatUpdate(val revision: Long, val changes: List<ChatChange>, val outline: ChatOutline? = null)

@Serializable
data class ChatOutline(val from: Int, val rows: List<ChatRowPlan>)

@Serializable
data class ChatSpan(val start: Int, val end: Int)

@Serializable
data class ChatEnd(val how: TurnEnd, val ms: Long, val separate: Boolean)

@Serializable
data class ChatTrail(
    val steps: Int,
    val decisions: Int,
    val helpers: Int,
    val failed: Int,
    val asking: Boolean,
    val ms: Long,
    val batches: List<ChatSpan>
)

@Serializable
data class ChatRowPlan(
    val item: Int,
    val rest: List<ChatSpan> = emptyList(),
    val live: Boolean = false,
    val work: ChatTrail? = null,
    val end: ChatEnd? = null
)

@Serializable
@JsonClassDiscriminator("change")
sealed interface ChatChange {
    @Serializable
    @SerialName("insert")
    data class Insert(val index: Int, val items: List<ChatItem>) : ChatChange

    @Serializable
    @SerialName("item")
    data class Item(val item: ChatItem) : ChatChange

    sealed interface Writing : ChatChange {
        val id: String
        val text: String
        val clip: ChatClip? get() = null
    }

    @Serializable
    @SerialName("text")
    data class Text(override val id: String, override val text: String) : Writing

    @Serializable
    @SerialName("toolText")
    data class ToolText(override val id: String, override val text: String, override val clip: ChatClip? = null) :
        Writing

    @Serializable
    @SerialName("remove")
    data class Remove(val id: String) : ChatChange

    @Serializable
    @SerialName("asks")
    data class Asks(val asks: List<ChatAsk>) : ChatChange

    @Serializable
    @SerialName("queued")
    data class Queued(val queued: List<ChatQueued>) : ChatChange

    @Serializable
    @SerialName("tasks")
    data class Tasks(val tasks: List<ChatTask>) : ChatChange

    @Serializable
    @SerialName("helpers")
    data class Helpers(val helpers: List<ChatHelper>) : ChatChange

    @Serializable
    @SerialName("commands")
    data class Commands(val commands: List<ChatCommand>) : ChatChange

    @Serializable
    @SerialName("settings")
    data class Settings(val settings: List<ChatSetting>) : ChatChange

    @Serializable
    @SerialName("peers")
    data class Peers(val peers: List<ChatPeer>) : ChatChange

    @Serializable
    @SerialName("facts")
    data class Facts(val facts: ChatFacts) : ChatChange

    @Serializable
    @SerialName("state")
    data class State(val state: ChatState, val now: ChatNow? = null) : ChatChange

    @Serializable
    @SerialName("reset")
    data class Reset(val destination: String) : ChatChange
}

@Serializable
enum class ChatState { AWAY, IDLE, WORKING, ASKING }

@Serializable
data class ChatClip(val head: Int, val tail: Int, val separator: String)

@Serializable
@JsonClassDiscriminator("kind")
sealed interface ChatNow {
    @Serializable
    @SerialName("thinking")
    data object Thinking : ChatNow

    @Serializable
    @SerialName("waiting")
    data object Waiting : ChatNow

    @Serializable
    @SerialName("retrying")
    data object Retrying : ChatNow

    @Serializable
    @SerialName("writing")
    data object Writing : ChatNow

    @Serializable
    @SerialName("tool")
    data class Tool(val item: String) : ChatNow

    @Serializable
    @SerialName("compacting")
    data object Compacting : ChatNow
}

@Serializable
data class ChatItem(val id: String, val at: Long, val body: ChatBody)

@Serializable
data class ChatRelay(
    val person: String = "",
    val agent: String = "",
    val agentLabel: String = "",
    val session: String = "",
    val project: String = "",
    val count: Int = 0,
    val sessionId: String? = null
)

@Serializable
@JsonClassDiscriminator("kind")
sealed interface ChatBody {
    @Serializable
    @SerialName("person")
    data class Person(
        val text: String,
        val by: ChatPerson? = null,
        val relay: ChatRelay? = null,
        val mentions: List<ChatMention> = emptyList(),
        val handoff: ChatMention? = null,
        val pictures: List<ChatPicture> = emptyList(),
        val files: List<ChatFile> = emptyList()
    ) : ChatBody

    @Serializable
    @SerialName("text")
    data class Text(val text: String, val live: Boolean = false) : ChatBody

    @Serializable
    @SerialName("reasoning")
    data class Reasoning(val text: String, val live: Boolean = false) : ChatBody

    @Serializable
    @SerialName("canvasFile")
    data class CanvasFile(val key: String, val name: String) : ChatBody

    @Serializable
    @SerialName("sources")
    data class Sources(val sources: List<ChatSource>) : ChatBody

    @Serializable
    @SerialName("tool")
    data class Tool(val tool: ChatTool) : ChatBody

    @Serializable
    @SerialName("pictures")
    data class Pictures(val pictures: List<ChatPicture>, val text: String = "") : ChatBody

    @Serializable
    @SerialName("turn")
    data class Turn(val end: TurnEnd, val ms: Long = 0) : ChatBody

    @Serializable
    @SerialName("note")
    data class Note(val note: ChatNote) : ChatBody
}

@Serializable
enum class TurnEnd { DONE, STOPPED, FAILED, REFUSED }

@Serializable
@JsonClassDiscriminator("kind")
sealed interface ChatNote {
    @Serializable
    @SerialName("compacted")
    data object Compacted : ChatNote

    @Serializable
    @SerialName("reverted")
    data object Reverted : ChatNote

    @Serializable
    @SerialName("signedOut")
    data object SignedOut : ChatNote

    @Serializable
    @SerialName("recap")
    data class Recap(val text: String) : ChatNote

    @Serializable
    @SerialName("failed")
    data class Failed(val error: String, val text: String = "") : ChatNote
}

@Serializable
data class ChatTool(
    val name: String,
    val kind: ChatToolKind,
    val state: ChatToolState,
    val target: String = "",
    val detail: ChatToolDetail? = null,
    val pictures: List<ChatPicture> = emptyList(),
    /** What the step says, and what it says of the pictures it worked with. */
    val words: String = "",
    val caption: String? = null
)

internal val ChatTool.liveText: String?
    get() = when {
        !state.isOpen -> null
        detail is ChatToolDetail.Command -> detail.output
        detail is ChatToolDetail.Plan && state != ChatToolState.ASKING -> detail.text
        else -> null
    }

@Serializable
enum class ChatToolKind { COMMAND, READ, EDIT, WRITE, SEARCH, WEB, AGENT, SKILL, QUESTION, PLAN, OTHER }

@Serializable
enum class ChatToolState {
    PREPARING,
    ASKING,
    RUNNING,
    DONE,
    FAILED,
    DENIED,
    STOPPED;

    val isOpen: Boolean get() = this == PREPARING || this == ASKING || this == RUNNING
}

@Serializable
data class ChatFileChange(
    val path: String,
    val added: Int,
    val removed: Int,
    val lines: List<ChangeLine>,
    val display: String? = null
)

@Serializable
@JsonClassDiscriminator("kind")
sealed interface ChatToolDetail {
    @Serializable
    @SerialName("command")
    data class Command(val command: String, val output: String = "", val background: Boolean = false) :
        ChatToolDetail

    @Serializable
    @SerialName("change")
    data class Change(val files: List<ChatFileChange>) : ChatToolDetail

    @Serializable
    @SerialName("output")
    data class Output(val text: String) : ChatToolDetail

    @Serializable
    @SerialName("mcp")
    data class Mcp(
        val server: String,
        val tool: String,
        val input: String,
        val output: String,
        val error: String,
        val ms: Long? = null
    ) : ChatToolDetail

    @Serializable
    @SerialName("question")
    data class Question(val questions: List<ChatQuestion>, val answers: List<String> = emptyList()) :
        ChatToolDetail

    @Serializable
    @SerialName("plan")
    data class Plan(val text: String) : ChatToolDetail

    @Serializable
    @SerialName("agent")
    data class Agent(
        val name: String = "",
        val steps: Int = 0,
        val doing: ChatStep? = null,
        val said: String = "",
        val children: List<ChatChild> = emptyList()
    ) : ChatToolDetail
}

@Serializable
data class ChatHelper(
    val id: String,
    val name: String,
    val task: String,
    val steps: Int,
    val doing: ChatStep? = null,
    val said: String
)

@Serializable
data class ChatChild(val id: String, val name: String, val model: String, val state: ChatToolState, val text: String)

@Serializable
data class ChatSource(val label: String, val url: String)

@Serializable
data class ChatStep(val kind: ChatToolKind, val target: String = "")

@Serializable
data class ChangeLine(val sign: ChangeSign, val text: String)

@Serializable
enum class ChangeSign { SAME, ADDED, REMOVED }

@Serializable
data class ChatQueued(
    val id: String,
    val text: String,
    val mentions: List<ChatMention> = emptyList(),
    val handoff: ChatMention? = null,
    val pictures: List<ChatPicture> = emptyList(),
    val files: List<ChatFile> = emptyList(),
    val by: ChatPerson? = null,
    val refused: String? = null,
    val terminal: Boolean = false,
    val given: ChatGiven? = null,
    val starting: Boolean = false
)

@Serializable
enum class ChatGiven { STEP, TURN }

@Serializable
data class ChatPicture(val name: String = "", val width: Int = 0, val height: Int = 0)

@Serializable
data class ChatFile(val name: String)

@Serializable
data class ChatCommand(
    val name: String,
    val description: String = "",
    val opens: ChatControl? = null,
    val terminal: Boolean = false,
    val origin: String? = null,
    val hint: String? = null
)

@Serializable
enum class ChatControl { MODEL, USAGE, SETTINGS }

@Serializable
data class ChatSetting(
    val key: String,
    val label: String,
    val description: String = "",
    val kind: ChatSettingKind,
    val value: String,
    val options: List<String> = emptyList(),
    val locked: Boolean = false,
    val refusal: String? = null
)

@Serializable
enum class ChatSettingKind { TOGGLE, CHOICE, TEXT, NUMBER }

@Serializable
data class ChatPerson(val id: String, val name: String)

@Serializable
data class ChatPeer(val terminal: String, val name: String, val agent: String, val place: String = "")

@Serializable
data class ChatMention(val name: String, val agent: String = "")

@Serializable
data class ChatTask(val text: String, val state: TaskState)

@Serializable
enum class TaskState { PENDING, WORKING, DONE }

@Serializable
data class ChatFacts(
    val agent: String? = null,
    val draftKey: String? = null,
    val model: String? = null,
    /** What a person calls the model, where the list of the agent's models does not have its id. */
    val modelName: String? = null,
    val effort: String? = null,
    val mode: ChatMode? = null,
    val folder: String? = null,
    val context: ChatContext? = null,
    val limits: List<UsageLimit> = emptyList(),
    val cost: Double? = null,
    val credits: ChatCredits? = null,
    val background: Int = 0
)

@Serializable
data class ChatContext(val tokens: Long, val window: Long, val used: Int, val level: UsageLevel)

@Serializable
data class ChatCredits(
    val used: Double,
    val limit: Double? = null,
    val share: Int? = null,
    val level: UsageLevel = UsageLevel.NORMAL
)

@Serializable
data class UsageLimit(
    val used: Int,
    val level: UsageLevel,
    val resetsAtMs: Long? = null,
    /** How long it counts and what, such as "Opus · week". */
    val window: String,
    /** All of it in words, such as "Opus, this week: 45% used". */
    val spoken: String
) {
    companion object {
        fun nearest(limits: List<UsageLimit>): UsageLimit? {
            val now = System.currentTimeMillis()
            return limits.filter { it.resetsAtMs == null || it.resetsAtMs > now }
                .maxWithOrNull(compareBy<UsageLimit> { it.level }.thenBy { it.used })
        }
    }
}

@Serializable
enum class UsageLevel { NORMAL, NEAR, REACHED }

@Serializable
data class ChatQuestion(
    val question: String,
    val header: String = "",
    val options: List<ChatOption>,
    val multiple: Boolean = false,
    val optional: Boolean = false
)

@Serializable
data class ChatOption(val label: String, val description: String = "")

@Serializable
data class ChatAsk(val id: String, val body: AskBody)

@Serializable
@JsonClassDiscriminator("kind")
sealed interface AskBody {
    @Serializable
    @SerialName("terminal")
    data object Terminal : AskBody

    @Serializable
    @SerialName("permission")
    data class Permission(val tool: ChatTool, val always: AskAlways? = null, val helper: String = "") : AskBody

    @Serializable
    @SerialName("question")
    data class Question(val questions: List<ChatQuestion>) : AskBody

    @Serializable
    @SerialName("plan")
    data class Plan(val text: String, val choices: List<PlanChoice>) : AskBody
}

@Serializable
enum class PlanChoice { GO, ASK, EDITS, AUTO, ALONE, HELPERS, LEAVE }

@Serializable
@JsonClassDiscriminator("kind")
sealed interface AskAlways {
    val session: Boolean

    @Serializable
    @SerialName("rule")
    data class Rule(val text: String, override val session: Boolean) : AskAlways

    @Serializable
    @SerialName("mode")
    data class Mode(val mode: ChatMode, override val session: Boolean) : AskAlways
}

@Serializable
enum class ChatMode { ASK, EDITS, PLAN, AUTO, RULES, UNRESTRICTED }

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
        is Plan -> fields("kind" to "plan", "choice" to choice)
    }
}
