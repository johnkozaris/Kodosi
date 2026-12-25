@file:OptIn(ExperimentalSerializationApi::class)

package com.kodosi.mobile.chat

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonClassDiscriminator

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
data class ChatFileChange(
    val path: String,
    val added: Int,
    val removed: Int,
    val lines: List<ChangeLine>,
    val display: String? = null
)

@Serializable
data class ChangeLine(val sign: ChangeSign, val text: String)

@Serializable
enum class ChangeSign { SAME, ADDED, REMOVED }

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
data class ChatStep(val kind: ChatToolKind, val target: String = "")

@Serializable
data class ChatTask(val text: String, val state: TaskState)

@Serializable
enum class TaskState { PENDING, WORKING, DONE }
