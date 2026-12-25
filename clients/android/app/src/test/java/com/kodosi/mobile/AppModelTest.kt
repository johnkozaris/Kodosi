package com.kodosi.mobile

import android.app.Application
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.UntakenEvent
import com.kodosi.mobile.runtime.event
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class)
class AppModelTest {
    @Test
    fun everyEventOfTheRuntimeReachesSomebody() {
        val app = AppModel(RuntimeEnvironment.getApplication())
        app.canvas.viewStep = { _, _ -> null }
        app.commands.transport = SentCommands().sink.transport
        app.receive(event("system.ready", ""))
        val contract = checkNotNull(javaClass.getResource("/desktop-runtime.json")).readText()
        val events = RuntimeJson.parseToJsonElement(contract).jsonObject.getValue("events").jsonObject
        val untaken = events.getValue("by type").jsonObject.keys.filter { type ->
            try {
                app.receive(event(type, ""))
                false
            } catch (_: UntakenEvent) {
                true
            } catch (_: IllegalArgumentException) {
                // Whoever took it missed what it says.
                false
            }
        }
        val onlyOnComputers = setOf(
            "meeting.notice",
            "meeting.request",
            "meeting.state",
            "project.show",
            "session.notice",
            "session.show",
            "system.restart",
            "term.bell",
            "term.notification"
        )
        // It ends a code for a new device, and this app shows none.
        val withoutUse = setOf("devices.link.offerResolved")
        val keptByTheCInterface = setOf("sharing.waiting")
        assertEquals(onlyOnComputers + withoutUse + keptByTheCInterface, untaken.toSet())
    }
}
