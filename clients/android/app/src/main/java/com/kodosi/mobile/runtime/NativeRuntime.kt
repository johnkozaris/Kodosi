package com.kodosi.mobile.runtime

import android.content.Context
import kotlinx.coroutines.delay

internal object NativeRuntime {
    init {
        System.loadLibrary("kodosi_android")
    }

    @JvmStatic external fun abiVersion(): Int

    @JvmStatic external fun protocolVersion(): Int

    @JvmStatic external fun setEnvironment(name: String, value: ByteArray): Boolean

    @JvmStatic external fun prepare(context: Context): Int

    @JvmStatic external fun setLanguage(language: String)

    @JvmStatic external fun start(receiver: RuntimeHandle): Long

    @JvmStatic external fun stop(handle: Long)

    @JvmStatic external fun lastStartFailure(): String?

    @JvmStatic external fun failureWords(code: Int): String

    @JvmStatic external fun sendCommand(handle: Long, json: ByteArray): Int

    @JvmStatic external fun log(level: Int, line: ByteArray): Int

    @JvmStatic external fun linkDecision(link: ByteArray, computer: ByteArray): ByteArray?

    @JvmStatic external fun isInvite(text: ByteArray): Boolean

    @JvmStatic
    external fun canvasLink(link: ByteArray, home: ByteArray, files: ByteArray, tabs: ByteArray): ByteArray?

    /** One step of the runtime's rule for a canvas view. An empty view is a session seen for the first time. */
    @JvmStatic external fun canvasStep(view: ByteArray, action: ByteArray): ByteArray?

    /**
     * The start of a question about a thing on the canvas: its key, the address of the browser's page
     * when it is the browser, and the words a person selected, which may be empty.
     */
    @JvmStatic external fun canvasQuestion(key: ByteArray, address: ByteArray, words: ByteArray): ByteArray?

    /** What a person has not sent yet, after one action on it. */
    @JvmStatic external fun draftStep(draft: ByteArray, action: ByteArray): ByteArray?

    /** Two pieces of text as one, with a space between them where their writing has one. */
    @JvmStatic external fun joinedWords(before: ByteArray, after: ByteArray): ByteArray?

    @JvmStatic external fun prose(text: ByteArray, folder: ByteArray, shown: ByteArray): ByteArray?

    @JvmStatic external fun proseWritten(text: ByteArray, folder: ByteArray, shown: ByteArray, drawn: Int): ByteArray?

    @JvmStatic external fun proseInline(text: ByteArray, names: ByteArray): ByteArray?

    @JvmStatic external fun pictureSide(head: ByteArray, width: Int, height: Int, length: Long): Int

    @JvmStatic external fun limits(): LongArray

    @JvmStatic
    external fun terminalConnect(handle: Long, sessionId: String, subscriptionId: String, generation: Long): Int

    @JvmStatic
    external fun terminalDisconnect(handle: Long, sessionId: String, subscriptionId: String, generation: Long): Int

    @JvmStatic external fun terminalInput(
        handle: Long,
        sessionId: String,
        incarnationId: String,
        subscriptionId: String,
        generation: Long,
        bytes: ByteArray
    ): Int

    @JvmStatic external fun videoWatch(handle: Long, pipe: String): Int

    @JvmStatic external fun videoRestart(handle: Long, pipe: String): Int

    @JvmStatic external fun videoUnwatch(handle: Long, pipe: String): Int

    @JvmStatic external fun talkHear(handle: Long, samples: FloatArray, count: Int): Int

    @JvmStatic
    external fun talkWords(
        handle: Long,
        done: ByteArray,
        pending: ByteArray,
        from: Double,
        to: Double,
        settled: Boolean
    ): Int

    @JvmStatic external fun talkSounded(handle: Long, sentence: Long, ended: Boolean): Int
}

/** What the contract allows for pictures and files, in the order of the bridge. */
internal object Limits {
    private val all = NativeRuntime.limits()
    val pictureHeadBytes = all[0].toInt()
    val pictureQuality = all[1].toInt()
    val pictureBytes = all[2]
    val fileBytes = all[3]
    val pastedFiles = all[4].toInt()
    val messageFiles = all[5].toInt()
    val messageBytes = all[6]
}

object Ffi {
    const val ABI_VERSION = 22
    const val PROTOCOL_VERSION = 174
    const val OK = 0
    const val RUNTIME_STOPPED = 5
    const val BUSY = 6
    const val SESSION_NOT_FOUND = 7
    const val STALE_SUBSCRIPTION = 8
    const val CHECKPOINT_REJECTED = 9
    const val LOG_WARNING = 1
    const val LOG_ERROR = 2
    const val VIDEO_TAKEN = 0
    const val VIDEO_FAILED = 1
    const val VIDEO_KEY = 1
    const val DETAIL_EXACT = 0
    const val DETAIL_CLEAR = 1
    const val TALK_MICROPHONE_RATE = 16_000
    const val TALK_VOICE_RATE = 24_000
    const val TALK_SOUND = 0
    const val TALK_SENTENCE_END = 1
    const val TALK_HUSH = 2
}

/**
 * Asks again while a queue of the engine is full, each time after twice as long: the engine does not say when there is
 * room again. Gives its last answer.
 */
internal suspend inline fun whileBusy(times: Int, ask: () -> Int): Int {
    var wait = 5L
    repeat(times) {
        val answer = ask()
        if (answer != Ffi.BUSY) return answer
        delay(wait)
        wait *= 2
    }
    return ask()
}
