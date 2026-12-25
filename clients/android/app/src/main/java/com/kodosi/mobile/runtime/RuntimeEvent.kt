package com.kodosi.mobile.runtime

import java.security.SecureRandom
import kotlin.uuid.Uuid
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull

@OptIn(ExperimentalSerializationApi::class)
val RuntimeJson = Json {
    ignoreUnknownKeys = true
    // The contract writes the values of an enum in lower case.
    decodeEnumsCaseInsensitive = true
    // Decoding errors go to the logs, and debug info would add chat and terminal text to them.
    exceptionsWithDebugInfo = false
}

class InvalidEvent(message: String) : IllegalArgumentException(message)

class UntakenEvent : IllegalArgumentException("nobody in the app takes it")

class RuntimeEvent(val type: String, val accountUserId: String?, val accountEpoch: Long, val payload: JsonObject) {
    fun string(key: String): String? = (payload[key] as? JsonPrimitive)?.takeIf { it.isString }?.contentOrNull

    fun bool(key: String): Boolean? = (payload[key] as? JsonPrimitive)?.takeIf { !it.isString }?.booleanOrNull

    operator fun get(key: String): JsonElement? = payload[key]

    /** Says that nobody in the app takes an event of this type. */
    fun untaken(): Nothing = throw UntakenEvent()

    /** What a failure means beyond its words: a person's No, nothing sent, only a refresh, or no answer in time. */
    val cause: String?
        get() = string("cause")

    companion object {
        fun parse(bytes: ByteArray): RuntimeEvent {
            val fields = RuntimeJson.parseToJsonElement(bytes.decodeToString()) as? JsonObject
                ?: throw InvalidEvent("an event is not an object")
            val type = (fields["type"] as? JsonPrimitive)?.takeIf { it.isString }?.content
            if (type.isNullOrEmpty() || !fields.containsKey("accountUserId")) {
                throw InvalidEvent("an event has no type or account")
            }
            val user = when (val value = fields["accountUserId"]) {
                is JsonNull -> null
                is JsonPrimitive -> value.takeIf { it.isString }?.content ?: throw InvalidEvent("invalid account")
                else -> throw InvalidEvent("invalid account")
            }
            val epoch = (fields["accountEpoch"] as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull
                ?: throw InvalidEvent("an event has no account epoch")
            return RuntimeEvent(type, user, epoch, fields)
        }
    }
}

object UuidV7 {
    private val random = SecureRandom()

    fun generate(): String {
        val now = System.currentTimeMillis()
        val bytes = ByteArray(16)
        random.nextBytes(bytes)
        for (index in 0 until 6) {
            bytes[index] = (now ushr (40 - 8 * index)).toByte()
        }
        bytes[6] = ((bytes[6].toInt() and 0x0F) or 0x70).toByte()
        bytes[8] = ((bytes[8].toInt() and 0x3F) or 0x80).toByte()
        return Uuid.fromByteArray(bytes).toHexDashString()
    }
}

fun fields(vararg values: Pair<String, Any?>): JsonObject = JsonObject(
    values.associate {
        it.first to element(it.second)
    }
)

private fun element(value: Any?): JsonElement = when (value) {
    null -> JsonNull
    is JsonElement -> value
    is String -> JsonPrimitive(value)
    is Enum<*> -> JsonPrimitive(value.name.lowercase())
    is Boolean -> JsonPrimitive(value)
    is Number -> JsonPrimitive(value)
    is Iterable<*> -> JsonArray(value.map(::element))
    else -> error("Unsupported command field: ${value::class.simpleName}")
}

inline fun <reified T> RuntimeEvent.value(key: String): T =
    RuntimeJson.decodeFromJsonElement(payload[key] ?: throw InvalidEvent("Missing $key in $type"))

/** The object as [T], or null when it does not fit. */
inline fun <reified T> JsonObject.decoded(): T? = runCatching { RuntimeJson.decodeFromJsonElement<T>(this) }.getOrNull()

fun JsonObject.string(key: String): String? = (get(key) as? JsonPrimitive)?.takeIf { it.isString }?.contentOrNull

fun JsonObject.number(key: String): Long? = (get(key) as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull

fun JsonObject.decimal(key: String): Double? = (get(key) as? JsonPrimitive)?.takeIf { !it.isString }?.doubleOrNull

fun JsonObject.flag(key: String): Boolean = (get(key) as? JsonPrimitive)?.booleanOrNull == true

fun JsonObject.strings(key: String): List<String> =
    (get(key) as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull }.orEmpty()

fun String.clippedUtf8(limit: Int): String {
    if (encodeToByteArray().size <= limit) return this
    var used = 0
    val result = StringBuilder()
    codePoints().forEachOrdered { point ->
        val chars = String(Character.toChars(point))
        val bytes = chars.encodeToByteArray().size
        if (used + bytes <= limit) {
            result.append(chars)
            used += bytes
        } else {
            used = limit
        }
    }
    return result.toString()
}
