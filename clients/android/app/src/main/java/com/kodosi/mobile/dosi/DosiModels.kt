@file:OptIn(ExperimentalSerializationApi::class)

package com.kodosi.mobile.dosi

import com.kodosi.mobile.chat.ChatFile
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonClassDiscriminator

@Serializable
data class DosiSnapshot(
    val state: State,
    val shared: Boolean,
    val syncProblem: String? = null,
    val items: List<DosiItem> = emptyList(),
    val earlier: Boolean = false,
    val asks: List<DosiAsk> = emptyList(),
    val last: DosiComputer? = null,
    val conversation: DosiConversation? = null
) {
    @Serializable
    enum class State { IDLE, WORKING, STOPPING, CONNECTING, UNAVAILABLE, OFF }

    val busy: Boolean get() = state == State.WORKING || state == State.STOPPING
}

@Serializable
data class DosiComputer(val device: String, val name: String)

@Serializable
data class DosiConversation(val id: String)

/** A message that waits on another computer until Dosi has time for it. */
@Serializable
data class DosiAsk(val item: String, val cancellation: String? = null)

@Serializable
data class DosiPage(val items: List<DosiItem>, val earlier: Boolean)

@Serializable
data class DosiItem(
    val id: String,
    val turn: String,
    val body: DosiBody,
    val computer: String? = null,
    val at: Long = 0
)

@Serializable
@JsonClassDiscriminator("kind")
sealed interface DosiBody {
    /** Whether Dosi still works on it. */
    val live: Boolean get() = false

    @Serializable
    @SerialName("person")
    data class Person(val text: String, val attachments: List<ChatFile> = emptyList()) : DosiBody

    @Serializable
    @SerialName("text")
    data class Text(val text: String, override val live: Boolean = false) : DosiBody

    @Serializable
    @SerialName("reasoning")
    data class Reasoning(val text: String, override val live: Boolean = false, val seconds: Long? = null) : DosiBody

    @Serializable
    @SerialName("tool")
    data class Tool(
        val action: Action,
        val status: Status,
        val target: DosiTarget? = null,
        val text: String? = null,
        val output: String? = null,
        val words: Words? = null
    ) : DosiBody {
        override val live: Boolean get() = status == Status.RUNNING
    }

    @Serializable
    @SerialName("question")
    data class Question(
        val question: String,
        val options: List<String> = emptyList(),
        val multiple: Boolean = false,
        val answer: List<String>? = null
    ) : DosiBody

    @Serializable
    @SerialName("notice")
    data class Notice(val tone: Tone, val text: String? = null) : DosiBody

    @Serializable
    enum class Action {
        LOOK,
        READ,
        TYPE,
        PRESS,
        START,
        INTERRUPT,
        CLOSE,
        SHOW,
        WAIT,
        POST,
        RUN,
        WRITE,
        EDIT,
        SEARCH,
        FETCH,
        PLAN,
        DELEGATE,
        OTHER
    }

    @Serializable
    enum class Status { RUNNING, DONE, FAILED }

    /** The whole step in words. */
    @Serializable
    data class Words(val step: String)

    @Serializable
    enum class Tone { STOPPED, FAILED, SIGNIN, FRESH, UNSENT }
}

@Serializable
data class DosiTarget(val kind: Kind, val value: String, val canvas: Place? = null) {
    @Serializable
    enum class Kind { TERMINAL, TERMINALS, PROJECT, PROJECTS, AGENT, FILE, URL, QUERY, COMMAND, TOOL }

    @Serializable
    data class Place(val key: String, val device: String? = null)
}
