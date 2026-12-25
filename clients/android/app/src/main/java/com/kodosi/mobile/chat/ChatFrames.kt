@file:OptIn(ExperimentalSerializationApi::class)

package com.kodosi.mobile.chat

import com.kodosi.mobile.chat.draft.MessageWords
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonClassDiscriminator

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
