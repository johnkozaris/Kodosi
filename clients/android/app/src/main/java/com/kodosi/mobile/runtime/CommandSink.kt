package com.kodosi.mobile.runtime

import com.kodosi.mobile.BuildConfig.KODOSI_FFI_OK
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.job
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject

/** A command failed, or nobody knows whether it worked. */
open class RuntimeFailure(message: String) : Exception(message)

/** Nothing left this phone, so the same can be sent again. */
class NotSent(message: String) : RuntimeFailure(message)

/** A person's own No, which needs no words. */
class Refused(message: String) : RuntimeFailure(message)

/** Why [work] failed, in words for a person. Null when it did not, or when they said No themselves. */
inline fun failureOf(otherwise: String, work: () -> Unit): String? = try {
    work()
    null
} catch (cancelled: CancellationException) {
    throw cancelled
} catch (_: Refused) {
    null
} catch (failure: Exception) {
    failure.localizedMessage ?: otherwise
}

/** Does [work] whose failure nobody has to hear about. */
inline fun quietly(work: () -> Unit) {
    failureOf("", work)
}

class CommandSink(private val words: Words) {
    private class Pending(val caller: Job, val answered: (RuntimeEvent) -> Unit) {
        val answer = CompletableDeferred<RuntimeEvent>()
    }

    @Volatile
    var transport: ((command: ByteArray) -> Int?)? = null

    @Volatile
    var frames: ((pipe: String, frame: ByteArray) -> Int?)? = null
    var onFailure: (String) -> Unit = {}

    @Volatile
    var accountUserId: String? = null
        private set

    @Volatile
    var accountEpoch: Long = 0
        private set
    private val pending = ConcurrentHashMap<String, Pending>()

    fun setAccount(userId: String?, epoch: Long) {
        if (epoch == accountEpoch && userId == accountUserId) return
        // The questions stay, because their answers still come and are no news.
        for (question in pending.values) question.answer.completeExceptionally(RuntimeFailure(words.accountChanged))
        accountUserId = userId
        accountEpoch = epoch
    }

    fun send(type: String, fields: Map<String, JsonElement> = emptyMap()): Int? {
        val transport = transport ?: return null
        val command = buildJsonObject {
            for ((key, value) in fields) put(key, value)
            if (!fields.containsKey("requestId")) put("requestId", JsonPrimitive(UuidV7.generate()))
            put("type", JsonPrimitive(type))
            put("accountUserId", accountUserId?.let(::JsonPrimitive) ?: JsonNull)
            put("accountEpoch", JsonPrimitive(accountEpoch))
        }
        return transport(command.toString().encodeToByteArray())
    }

    /** Hands a whole frame for a pipe to the runtime. */
    fun sendFrame(pipe: String, frame: ByteArray): Int? = frames?.invoke(pipe, frame)

    fun perform(type: String, fields: Map<String, JsonElement> = emptyMap(), accepted: () -> Unit = {}) {
        val result = send(type, fields)
        if (result == KODOSI_FFI_OK) accepted() else onFailure(failure(result).message.orEmpty())
    }

    /** Sends a command and waits for its end. [answered] runs before the app reads the event after the answer. */
    suspend fun request(
        type: String,
        fields: Map<String, JsonElement> = emptyMap(),
        answered: (RuntimeEvent) -> Unit = {}
    ): RuntimeEvent {
        val requestId = (fields["requestId"] as? JsonPrimitive)?.content ?: UuidV7.generate()
        val waiting = Pending(currentCoroutineContext().job, answered)
        pending[requestId] = waiting
        val result = send(type, fields + ("requestId" to JsonPrimitive(requestId)))
        if (result != KODOSI_FFI_OK) {
            pending.remove(requestId)
            throw failure(result)
        }
        // The library answers whatever it took, also when its time for a command is over. Until then the question stays,
        // even if its caller gives up.
        return waiting.answer.await()
    }

    /** Gives the end of a command to whoever waits for it. False when nobody ever did. */
    fun receive(event: RuntimeEvent): Boolean {
        val waiting = event.string("requestId")?.let(pending::remove) ?: return false
        if (waiting.answer.isCompleted) return true
        if (event.type != "command.error") {
            // A caller that gave up runs its own end only after this event.
            if (waiting.caller.isActive) waiting.answered(event)
            waiting.answer.complete(event)
            return true
        }
        val message = event.string("message") ?: words.didNotWork
        waiting.answer.completeExceptionally(
            when (event.cause) {
                "declined" -> Refused(message)
                "notSent" -> NotSent(message)
                else -> RuntimeFailure(message)
            }
        )
        return true
    }

    /** The runtime stopped, so no answer comes any more. */
    fun cancelPending() {
        val error = RuntimeFailure(words.unavailable)
        for (request in pending.keys) pending.remove(request)?.answer?.completeExceptionally(error)
    }

    private fun failure(result: Int?) = NotSent(result?.let(words::rejected) ?: words.unavailable)
}
