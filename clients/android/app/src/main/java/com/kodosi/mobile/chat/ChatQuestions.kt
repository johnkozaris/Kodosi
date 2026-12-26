@file:OptIn(ExperimentalSerializationApi::class)

package com.kodosi.mobile.chat

import com.kodosi.mobile.runtime.fields
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonClassDiscriminator
import kotlinx.serialization.json.JsonObject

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
    data class Permission(
        val tool: ChatTool,
        val always: AskAlways? = null,
        val helper: String = "",
        val reason: String = ""
    ) : AskBody

    @Serializable
    @SerialName("question")
    data class Question(val questions: List<ChatQuestion>) : AskBody

    @Serializable
    @SerialName("plan")
    data class Plan(val text: String, val choices: List<PlanChoice>) : AskBody
}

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

/** What a person gives to a question: one of its options by its place, or words of their own. */
sealed interface ChatPick {
    val field: Any

    data class Option(val place: Int) : ChatPick {
        override val field get() = place
    }

    data class Words(val words: String) : ChatPick {
        override val field get() = words
    }
}

sealed interface ChatAnswer {
    data object Allow : ChatAnswer

    data object Always : ChatAnswer

    data class Deny(val text: String?) : ChatAnswer

    data class Answers(val answers: List<List<ChatPick>>) : ChatAnswer

    data class Plan(val choice: PlanChoice) : ChatAnswer

    fun json(): JsonObject = when (this) {
        Allow -> fields("kind" to "allow")
        Always -> fields("kind" to "always")
        is Deny -> if (text == null) fields("kind" to "deny") else fields("kind" to "deny", "text" to text)
        is Answers -> fields("kind" to "answers", "answers" to answers.map { it.map(ChatPick::field) })
        is Plan -> fields("kind" to "plan", "choice" to choice)
    }
}
