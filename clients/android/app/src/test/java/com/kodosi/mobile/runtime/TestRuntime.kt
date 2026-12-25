package com.kodosi.mobile.runtime

import com.kodosi.mobile.BuildConfig.KODOSI_FFI_OK
import com.kodosi.mobile.canvas.CanvasStore
import com.kodosi.mobile.chat.ChatStore
import com.kodosi.mobile.chat.UnsentWords
import com.kodosi.mobile.runtime.PipeLinks
import kotlinx.coroutines.CoroutineScope
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject

val TestWords = Words({ "words $it" }, { "rejected $it" })

/** A canvas store for tests, which run without the runtime: its canvas views draw nothing. */
fun testCanvasStore(sink: CommandSink, scope: CoroutineScope) =
    CanvasStore(sink, TestWords, scope).apply { viewStep = { _, _ -> null } }

fun testChatStore(sink: CommandSink, scope: CoroutineScope): ChatStore {
    UnsentWords.rule = ::testDraftRule
    return ChatStore(sink, TestWords, PipeLinks(sink, scope), scope)
}

/**
 * A stand-in for the engine's rule for unsent words, because these tests run without the engine. It is not the rule.
 * It puts the pieces in their order with a mark between them and takes sent words from the front. How words really
 * join is the engine's to say, and the engine's own tests say it, so no test here can depend on it.
 */
internal fun testDraftRule(draft: ByteArray, action: ByteArray): ByteArray {
    val text = RuntimeJson.parseToJsonElement(draft.decodeToString()).jsonObject.string("text")
    val step = RuntimeJson.parseToJsonElement(action.decodeToString()).jsonObject
    val words = ((step["kept"] ?: step["draft"])?.jsonObject ?: step).string("text")
    if (words.isEmpty()) return draft
    val next = when (step.string("type")) {
        "append", "line" -> pieces(text, words)
        "join", "returned" -> pieces(words, text)
        else -> text.removePrefix(words)
    }
    return fields("text" to next, "literal" to next.startsWith("/")).toString().encodeToByteArray()
}

/** Words in their order, as the stand-in leaves them in a draft. */
internal fun pieces(vararg words: String): String = words.filter(String::isNotEmpty).joinToString("|")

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

class SentCommands(var result: Int = KODOSI_FFI_OK) {
    val commands = mutableListOf<JsonObject>()
    val sink = CommandSink(TestWords).also { sink ->
        sink.transport = { bytes ->
            commands += RuntimeJson.parseToJsonElement(bytes.decodeToString()).jsonObject
            result
        }
        sink.frames = { pipe, frame ->
            commands += fields("type" to "frame", "pipe" to pipe, "data" to frame.decodeToString())
            result
        }
    }

    val types: List<String> get() = commands.map { it.string("type") }

    fun last(type: String): JsonObject = commands.last { it.string("type") == type }

    fun reply(operation: String, fields: String = ""): RuntimeEvent =
        answer(last(operation).string("requestId"), operation, fields).also(sink::receive)

    /** Nobody knows whether the last one worked. */
    fun lose(operation: String) =
        sink.receive(refusal(last(operation).string("requestId"), operation, "No answer arrived in time.", "timedOut"))
}

fun JsonObject.string(key: String): String = (this[key] as JsonPrimitive).content
