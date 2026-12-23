package com.kodosi.mobile.runtime

import kotlin.properties.Delegates

/** What the app has on its screen. From it the runtime knows what the person sees. */
class ScreenReport(private val commands: CommandSink) {
    /** The session that the person looks at. */
    var session: String? by told(null)

    /** The conversation with Dosi. */
    var dosi: Boolean by told(false)

    /** The project whose conversation shows down to its end. */
    var project: String? by told(null)

    private fun <T> told(start: T) = Delegates.observable(start) { _, before, now -> if (now != before) tell() }

    fun tell() {
        commands.perform(
            "app.shows",
            fields(
                "sessionIds" to listOfNotNull(session),
                "dosi" to dosi,
                "projectId" to project,
                "watching" to true,
                "onScreen" to true
            )
        )
    }
}
