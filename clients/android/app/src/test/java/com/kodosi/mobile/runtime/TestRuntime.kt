package com.kodosi.mobile.runtime

import com.kodosi.mobile.canvas.CanvasStore
import com.kodosi.mobile.canvas.DocumentLinks
import com.kodosi.mobile.chat.ChatStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject

val TestWords = Words({ "words $it" }, { "rejected $it" })

/** A canvas store for tests, which run without the runtime: its canvas views draw nothing. */
fun testCanvasStore(sink: CommandSink, scope: CoroutineScope) =
    CanvasStore(sink, TestWords, scope).apply { viewStep = { _, _ -> null } }

fun testChatStore(sink: CommandSink, scope: CoroutineScope) =
    ChatStore(sink, TestWords, DocumentLinks(sink, scope), scope)

fun event(json: String): RuntimeEvent = RuntimeEvent.parse(json.encodeToByteArray())

fun event(type: String, fields: String): RuntimeEvent =
    event("""{"type":"$type","accountUserId":null,"accountEpoch":0${if (fields.isEmpty()) "" else ",$fields"}}""")

fun answer(requestId: String, operation: String, fields: String = ""): RuntimeEvent = event(
    if (fields.isEmpty()) "command.done" else "command.result",
    """"requestId":"$requestId","operation":"$operation"${if (fields.isEmpty()) "" else ",$fields"}"""
)

fun refusal(requestId: String, operation: String, message: String, cause: String? = null): RuntimeEvent = event(
    "command.error",
    """"requestId":"$requestId","operation":"$operation","message":"$message","cause":${cause?.let { "\"$it\"" }}"""
)

class SentCommands(var result: Int = Ffi.OK) {
    val commands = mutableListOf<JsonObject>()
    val sink = CommandSink(TestWords).also { sink ->
        sink.transport = { bytes ->
            commands += RuntimeJson.parseToJsonElement(bytes.decodeToString()).jsonObject
            result
        }
    }

    val types: List<String> get() = commands.map { it.string("type") }

    fun last(type: String): JsonObject = commands.last { it.string("type") == type }

    fun reply(operation: String, fields: String = ""): RuntimeEvent =
        answer(last(operation).string("requestId"), operation, fields).also(sink::receive)
}

fun JsonObject.string(key: String): String = (this[key] as JsonPrimitive).content
