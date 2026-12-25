package com.kodosi.mobile.canvas.screen

import com.kodosi.mobile.canvas.Canvas
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.answer
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.testCanvasStore
import com.kodosi.mobile.sessions.RuntimeSession
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DesktopControlTest {
    private val sent = SentCommands()
    private val session = RuntimeSession(
        id = "session",
        incarnationId = "process",
        kind = RuntimeSession.Kind.REMOTE,
        name = "Session",
        isOwner = true,
        status = RuntimeSession.Status.RUNNING,
        connectionState = RuntimeSession.Connection.CONNECTED,
        isWorking = false,
        isConnected = true,
        canControl = true,
        hasPrivateDesktop = true
    )
    private val computer = DesktopState.Computer("target", "Computer")
    private val idle = RuntimeJson.decodeFromString<DesktopState>(
        """{"phase":"idle","generation":0,"revision":null,"run":null,"window":null,
            "activity":null,"marker":null,"mine":false,"inputGeneration":null,"canResume":false,
            "watching":[],"driver":null,"watchable":true,"canWatch":false,"result":null}"""
    )
    private val human = idle.copy(
        phase = DesktopState.Phase.HUMAN,
        generation = 1,
        revision = 1,
        run = "run",
        computer = computer,
        canWatch = true,
        mine = true,
        inputGeneration = 1,
        canResume = true
    )
    private val voice = human.copy(phase = DesktopState.Phase.LIVE, generation = 2, revision = 2, inputGeneration = 3)

    private fun TestScope.lastIntent(): JsonObject {
        testScheduler.runCurrent()
        return sent.last("canvas.request").getValue("request").jsonObject.getValue("intent").jsonObject
    }

    private fun desktopReply(state: DesktopState) =
        """"answer":{"answer":"desktop","state":${RuntimeJson.encodeToString(state)}}"""

    private fun TestScope.reply(state: DesktopState, request: JsonObject = sent.last("canvas.request")) {
        sent.sink.receive(answer(request.string("requestId"), "canvas.request", desktopReply(state)))
        testScheduler.runCurrent()
    }

    private suspend fun TestScope.decisions(control: DesktopControl) {
        val ready = async(start = CoroutineStart.UNDISPATCHED) { control.liveReady() }
        assertEquals(fields("do" to "liveReady"), lastIntent())
        reply(idle.copy(decisions = true))
        assertTrue(ready.await())
    }

    @Test
    fun sharingWhileAWindowReadIsPendingCannotRestoreControl() = runTest {
        val store = testCanvasStore(sent.sink, backgroundScope)
        val active = session.copy(canvas = Canvas(desktopRevision = 1))
        val control = store.desktop(active)
        testScheduler.runCurrent()
        store.observe(listOf(active.copy(sharedWith = listOf("friend"), hasPrivateDesktop = false)))
        reply(human)
        assertNull(control.state.value)
        assertFalse(control.watching.value)
    }

    @Test
    fun restoringPipesRechecksTheSameRevisionWithoutRestoringAnOldWriter() = runTest {
        val store = testCanvasStore(sent.sink, backgroundScope)
        val active = session.copy(canvas = Canvas(desktopRevision = 1))
        val control = store.desktop(active)
        testScheduler.runCurrent()
        val previous = sent.last("canvas.request")
        store.renewDesktops()
        store.observe(listOf(active))
        reply(human, previous)
        assertNull(control.state.value)
        assertEquals(fields("do" to "state"), lastIntent())
        assertTrue(previous["requestId"] != sent.last("canvas.request")["requestId"])
        reply(human.copy(mine = false, inputGeneration = null, canResume = false))
        assertNull(control.failure.value)
        assertFalse(control.state.value!!.mine)
        assertFalse(control.watching.value)
    }

    @Test
    fun sharingDuringSpeechDiscardsTheReplyAndAllPendingInput() = runTest {
        val store = testCanvasStore(sent.sink, backgroundScope)
        val control = store.desktop(session.copy(canvas = Canvas(desktopRevision = 1)))
        testScheduler.runCurrent()
        reply(human)
        control.watch()
        decisions(control)
        control.startTakeover(human)
        assertEquals(fields("do" to "liveStart", "run" to "run", "generation" to 1), lastIntent())
        reply(voice)
        val grant = requireNotNull(control.takeover.value)
        val reading = async(start = CoroutineStart.UNDISPATCHED) {
            runCatching { control.liveRequest(grant, "liveRead") }
        }
        assertEquals(fields("do" to "liveRead", "run" to "run", "generation" to 2), lastIntent())
        store.observe(listOf(session.copy(sharedWith = listOf("friend"), hasPrivateDesktop = false)))
        reply(voice.copy(controls = listOf(DesktopState.Control("ref", "Play", "button"))))
        assertTrue(reading.await().exceptionOrNull() is CancellationException)
        assertNull(control.takeover.value)
        assertFalse(control.liveReady())
        val press = runCatching { control.liveRequest(grant, "liveAct", "reference" to "ref") }
        assertTrue(press.exceptionOrNull() is CancellationException)
        assertEquals(fields("do" to "liveRead", "run" to "run", "generation" to 2), lastIntent())
    }

    @Test
    fun restoredStateAndALateTakeoverAfterClosingTheViewerNeverOpenTheMicrophone() = runTest {
        val store = testCanvasStore(sent.sink, backgroundScope)
        val control = store.desktop(session.copy(canvas = Canvas(desktopRevision = 2)))
        testScheduler.runCurrent()
        reply(voice)
        control.watch()
        assertTrue(control.watching.value)
        assertNull(control.takeover.value)
        store.observe(listOf(session.copy(canvas = Canvas(desktopRevision = 3))))
        testScheduler.runCurrent()
        val current = human.copy(
            phase = DesktopState.Phase.AGENT,
            mine = false,
            revision = 3,
            generation = 3,
            inputGeneration = 4
        )
        reply(current)
        decisions(control)
        control.startTakeover(current)
        assertEquals(fields("do" to "liveStart", "run" to "run", "generation" to 3), lastIntent())
        control.hide()
        reply(voice.copy(revision = 4, generation = 4))
        assertNull(control.takeover.value)
        assertEquals(fields("do" to "stop", "run" to "run"), lastIntent())
    }

    @Test
    fun decisionsOnlyResolveUnmatchedPhrasesWithinTheCurrentOffer() = runTest {
        val play = DesktopState.Control("one", "Play", "button")
        val next = DesktopState.Control("two", "Next", "button")
        val offer = voice.copy(controls = listOf(play, next))
        val local: suspend (String) -> String? = { error("No model call for exact or absent choices") }
        assertEquals(play, offer.copy(choice = "one").liveChoice(local))
        assertNull(offer.liveChoice(local))
        assertNull(offer.copy(choice = "old").liveChoice(local))
        val unmatched = offer.copy(target = "start the video")
        assertEquals(
            next,
            unmatched.liveChoice { basis ->
                assertEquals("one", basis)
                "two"
            }
        )
        assertNull(unmatched.liveChoice { "stale" })
        assertNull(unmatched.copy(controls = listOf(play, play.copy(label = "Other"))).liveChoice { "one" })
    }
}
