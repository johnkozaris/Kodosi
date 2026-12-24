package com.kodosi.mobile.terminal

import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.fields
import kotlinx.serialization.json.JsonObject

/**
 * Whether this phone has the keyboard of a session. The session's computer gives it to one device at a time.
 * [tell] sends a command about the current link, and answers whether it went out.
 */
internal class TerminalFocus(private val tell: (command: String, fields: JsonObject) -> Boolean) {
    var held = false
        private set
    private var request: String? = null
    private var refused = false

    /** The person did something in the terminal since the phone got the keyboard. */
    private var acted = true

    /** The request said that the person only came back to the page. */
    private var returning = false

    val isIdle: Boolean get() = !held && request == null

    /** The person uses the terminal. True when the phone already has its keyboard, and has to say so again. */
    fun act(): Boolean {
        acted = true
        return held && request == null
    }

    fun ask() {
        val next = UuidV7.generate()
        request = next
        returning = !acted
        if (!tell("session.focus", fields("requestId" to next, "returning" to returning))) request = null
    }

    fun give() {
        if (isIdle) return
        reset()
        refused = false
        // A link that is gone has no keyboard to give back.
        val _ = tell("session.blur", fields())
    }

    /** A new link starts without the keyboard. */
    fun reset() {
        held = false
        request = null
    }

    /** True when the phone has the keyboard now. */
    fun applied(answered: String?): Boolean {
        if (request == null || answered != request) return false
        request = null
        held = true
        refused = false
        if (returning && acted) ask() else acted = false
        return true
    }

    /** One refusal can come from the device that just had the keyboard, so the phone asks once more. */
    fun rejected(answered: String?) {
        if (request == null || answered != request) return
        request = null
        if (refused) return
        refused = true
        ask()
    }
}
