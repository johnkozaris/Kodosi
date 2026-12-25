@file:OptIn(ExperimentalSerializationApi::class)

package com.kodosi.mobile.chat

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonClassDiscriminator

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
enum class ChatMode { ASK, EDITS, PLAN, AUTO, RULES, UNRESTRICTED }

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
