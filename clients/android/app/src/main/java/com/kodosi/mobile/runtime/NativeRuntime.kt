package com.kodosi.mobile.runtime

import android.content.Context

internal object NativeRuntime {
    init {
        System.loadLibrary("kodosi_android")
    }

    /** Whether the app was built with the runtime that it carries. */
    @JvmStatic external fun matches(): Boolean

    @JvmStatic external fun setEnvironment(name: String, value: ByteArray): Boolean

    @JvmStatic external fun prepare(context: Context): Int

    @JvmStatic external fun setLanguage(language: String)

    @JvmStatic external fun start(receiver: RuntimeHandle): Long

    @JvmStatic external fun stop(handle: Long)

    @JvmStatic external fun lastStartFailure(): String?

    @JvmStatic external fun failureWords(code: Int): String

    @JvmStatic external fun nextNews(handle: Long, pipe: ByteArray): ByteArray?

    @JvmStatic external fun sendCommand(handle: Long, json: ByteArray): Int

    @JvmStatic external fun pipeSend(handle: Long, pipe: String, frame: ByteArray): Int

    @JvmStatic external fun log(level: Int, line: ByteArray): Int

    @JvmStatic external fun linkDecision(link: ByteArray, computer: ByteArray): ByteArray?

    @JvmStatic external fun isInvite(text: ByteArray): Boolean

    @JvmStatic external fun isDeviceLink(text: ByteArray, approve: Boolean): Boolean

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

    @JvmStatic external fun terminalConnect(handle: Long, sessionId: String, view: Long): Int

    @JvmStatic external fun terminalDisconnect(handle: Long, view: Long): Int

    @JvmStatic external fun terminalInput(handle: Long, view: Long, bytes: ByteArray): Int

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
