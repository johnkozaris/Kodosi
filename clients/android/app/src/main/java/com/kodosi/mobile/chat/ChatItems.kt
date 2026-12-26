@file:OptIn(ExperimentalSerializationApi::class)

package com.kodosi.mobile.chat

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonClassDiscriminator

@Serializable
data class ChatItem(val id: String, val at: Long, val body: ChatBody)

@Serializable
@JsonClassDiscriminator("kind")
sealed interface ChatBody {
    @Serializable
    @SerialName("person")
    data class Person(
        val text: String,
        val fromNote: FromNote? = null,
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
enum class TurnEnd { DONE, STOPPED, FAILED, REFUSED }

@Serializable
data class ChatPerson(val id: String, val name: String)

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
data class ChatMention(val name: String, val agent: String = "")

@Serializable
data class ChatPeer(val terminal: String, val name: String, val agent: String, val place: String = "")

@Serializable
data class ChatPicture(val name: String = "", val width: Int = 0, val height: Int = 0)

@Serializable
data class ChatFile(val name: String)

/** The note that a person asks about, apart from their words. */
@Serializable
data class FromNote(val name: String, val text: String = "")

@Serializable
data class ChatSource(val label: String, val url: String)

@Serializable
data class ChatQueued(
    val id: String,
    val text: String,
    val fromNote: FromNote? = null,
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
