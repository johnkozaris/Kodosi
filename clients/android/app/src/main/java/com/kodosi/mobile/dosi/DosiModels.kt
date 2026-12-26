@file:OptIn(ExperimentalSerializationApi::class)

package com.kodosi.mobile.dosi

import com.kodosi.mobile.chat.ChatFile
import com.kodosi.mobile.chat.FromNote
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonClassDiscriminator

@Serializable
data class DosiSnapshot(
    val syncProblem: String? = null,
    val items: List<DosiItem> = emptyList(),
    val earlier: Boolean = false,
    val asks: List<DosiAsk> = emptyList(),
    val last: DosiComputer? = null,
    val conversation: DosiConversation? = null
)

/** How Dosi is, as the runtime tells it. */
@Serializable
data class DosiStatus(
    val state: State = State.OFF,
    /** The turn that runs. */
    val turn: String? = null,
    /** The other computer on which Dosi works. */
    val workingOn: String? = null,
    val mood: DosiMood = DosiMood.OFF,
    /** A few words for the place beside Dosi's face or name. */
    val line: String = "",
    /** Dosi works, and nothing of what it says or does shows yet. */
    val pending: Boolean = false,
    /** How many questions wait for the person. */
    val questions: Int = 0,
    /** What the person asked for on this device is there, and they did not look yet. */
    val news: Boolean = false,
    val takesMessages: Boolean = false,
    /** The computer on which Dosi answers this phone. */
    val computer: DosiComputer? = null
) {
    @Serializable
    enum class State { IDLE, WORKING, STOPPING, CONNECTING, UNAVAILABLE, OFF }

    val on: Boolean get() = state != State.OFF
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
    data class Person(val text: String, val fromNote: FromNote? = null, val attachments: List<ChatFile> = emptyList()) :
        DosiBody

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
data class DosiTarget(val kind: Kind, val value: String) {
    @Serializable
    enum class Kind { TERMINAL, TERMINALS, PROJECT, PROJECTS, AGENT, FILE, URL, QUERY, COMMAND, TOOL }
}
