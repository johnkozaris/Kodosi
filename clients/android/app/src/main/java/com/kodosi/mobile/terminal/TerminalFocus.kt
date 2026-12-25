package com.kodosi.mobile.terminal

import com.kodosi.mobile.runtime.fields
import kotlinx.serialization.json.JsonObject

/** Whether this phone has the keyboard of a session. [tell] sends a command about the current link, and answers whether it went out. */
internal class TerminalFocus(private val tell: (command: String, fields: JsonObject) -> Boolean) {
    var held = false
        private set

    /** The person did something in the terminal since the session last heard of the keyboard, and did not only come back to the page. */
    private var acted = true

    fun act() {
        acted = true
    }

    fun take() {
        held = tell("session.focus", fields("returning" to !acted))
        if (held) acted = false
    }

    fun give() {
        if (!held) return
        held = false
        val _ = tell("session.blur", fields())
    }

    /** The runtime takes the keyboard back from a link that ends. */
    fun reset() {
        held = false
    }
}
