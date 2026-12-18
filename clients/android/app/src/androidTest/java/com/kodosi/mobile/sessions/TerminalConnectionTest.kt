package com.kodosi.mobile.sessions

import android.view.InputDevice
import android.view.KeyEvent
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.kodosi.mobile.AndroidWords
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.Ffi
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.TerminalLink
import com.kodosi.mobile.runtime.TerminalRuntime
import java.nio.ByteBuffer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class TerminalConnectionTest {
    @Test
    fun inputIncludingReturnMustFitOneRuntimeWrite() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(link))
            fixture.runtime.succeed(link)
            val paste = ByteArray(1024 * 1024) { 'a'.code.toByte() }
            assertFalse(fixture.connection.send(paste + '\r'.code.toByte()))
            assertTrue(fixture.connection.send(paste))
            assertArrayEquals(paste, withTimeout(5_000) { fixture.runtime.inputs.receive() })
        }
    }

    @Test
    fun aRejectedInputInvalidatesTheLinkBeforeLaterKeystrokes() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            fixture.runtime.inputResult = Ffi.STALE_SUBSCRIPTION
            assertTrue(fixture.connection.send("first".encodeToByteArray()))
            assertTrue(fixture.connection.send("\r".encodeToByteArray()))
            assertEquals(Ffi.OK, install(link))
            fixture.runtime.succeed(link)
            withTimeout(5_000) { fixture.connection.state.first { it is TerminalConnection.State.Failed } }
            assertEquals(Ffi.STALE_SUBSCRIPTION, install(link))
            assertArrayEquals("first".encodeToByteArray(), fixture.runtime.inputs.tryReceive().getOrThrow())
            assertTrue(fixture.runtime.inputs.tryReceive().isFailure)
        }
    }

    @Test
    fun inputWaitsForItsCheckpointAndConnectResultAndKeepsItsOrder() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertTrue(fixture.connection.send("first".encodeToByteArray()))
            assertTrue(fixture.connection.send("second".encodeToByteArray()))
            assertTrue(fixture.runtime.inputs.tryReceive().isFailure)

            assertEquals(Ffi.OK, install(link))
            assertEquals(TerminalConnection.State.Connecting, fixture.connection.state.value)
            fixture.runtime.succeed(link)
            assertArrayEquals("first".encodeToByteArray(), withTimeout(5_000) { fixture.runtime.inputs.receive() })
            assertArrayEquals("second".encodeToByteArray(), withTimeout(5_000) { fixture.runtime.inputs.receive() })
            assertTrue(fixture.connection.send("third".encodeToByteArray()))
            assertArrayEquals("third".encodeToByteArray(), withTimeout(5_000) { fixture.runtime.inputs.receive() })
        }
    }

    @Test
    fun closingDiscardsUnsentInputAndRejectsALateCheckpoint() = runBlocking {
        for (checkpointInstalled in listOf(false, true)) {
            Fixture().use { fixture ->
                val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
                assertTrue(fixture.connection.send("never".encodeToByteArray()))
                if (checkpointInstalled) assertEquals(Ffi.OK, install(link))
                fixture.connection.close()

                fixture.runtime.succeed(link)
                assertEquals(Ffi.STALE_SUBSCRIPTION, install(link))
                withTimeout(5_000) { fixture.scope.coroutineContext[Job]!!.children.toList().joinAll() }
                assertTrue(fixture.runtime.inputs.tryReceive().isFailure)
            }
        }
    }

    @Test
    fun aFocusThatComesBackTakesNoSizeUntilAPersonTouchesTheTerminal() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(link))
            fixture.runtime.succeed(link)
            val opened = withTimeout(5_000) { fixture.focuses.receive() }
            assertFalse(opened.returning)
            link.onControl(applied(opened))

            fixture.connection.act()
            val touched = withTimeout(5_000) { fixture.focuses.receive() }
            assertFalse(touched.returning)
            link.onControl(applied(touched))

            fixture.connection.show(false)
            fixture.connection.show(true)
            val back = withTimeout(5_000) { fixture.focuses.receive() }
            assertTrue(back.returning)
            fixture.connection.act()
            assertTrue(fixture.focuses.tryReceive().isFailure)
            link.onControl(applied(back))
            assertFalse(withTimeout(5_000) { fixture.focuses.receive() }.returning)
        }
    }

    @Test
    fun clipboardConsentAppliesOnceToTheSameFocusedTerminal() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(link))
            fixture.runtime.succeed(link)
            link.onControl(applied(withTimeout(5_000) { fixture.focuses.receive() }))
            val request = requireNotNull(fixture.connection.clipboardReader())
            fixture.connection.inputFocus(false)
            fixture.connection.inputFocus(true)
            link.onControl(applied(withTimeout(5_000) { fixture.focuses.receive() }))
            assertFalse(request("stale"))
            val replaced = requireNotNull(fixture.connection.clipboardReader())
            val current = requireNotNull(fixture.connection.clipboardReader())
            assertFalse(replaced("replaced"))
            assertTrue(current("abc"))
            assertFalse(current("twice"))
            assertArrayEquals(
                "\u001b]52;c;YWJj\u0007".encodeToByteArray(),
                withTimeout(5_000) { fixture.runtime.inputs.receive() }
            )
        }
    }

    @Test
    fun aKeptScreenTakesNoInputUntilTheTerminalIsLiveAgain() = runBlocking {
        Fixture().use { fixture ->
            val first = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(first))
            fixture.runtime.succeed(first)
            assertFalse(fixture.connection.showsKeptScreen.value)

            fixture.connection.show(false)
            first.onControl("""{"type":"term.closed","reason":"gone"}""".encodeToByteArray())
            assertEquals(TerminalConnection.State.Connecting, fixture.connection.state.value)
            assertTrue(fixture.connection.showsKeptScreen.value)
            fixture.connection.show(true)
            val second = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertFalse(fixture.connection.send("1\r".encodeToByteArray()))
            assertEquals(Ffi.OK, install(second))
            assertFalse(fixture.connection.send("2\r".encodeToByteArray()))
            fixture.runtime.succeed(second)
            assertEquals(TerminalConnection.State.Rendered, fixture.connection.state.value)
            assertFalse(fixture.connection.showsKeptScreen.value)
            assertTrue(fixture.connection.send("typed".encodeToByteArray()))
            assertArrayEquals("typed".encodeToByteArray(), withTimeout(5_000) { fixture.runtime.inputs.receive() })
        }
    }

    @Test
    fun canvasKeepsTheSameLiveTerminalWithoutAcceptingBackgroundTyping() = runBlocking {
        Fixture().use { fixture ->
            val first = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(first))
            fixture.runtime.succeed(first)
            fixture.store.watch("fixture", true)
            fixture.connection.park()
            assertFalse(fixture.connection.send("covered".encodeToByteArray()))
            fixture.connection.show(true)
            fixture.connection.type(byteArrayOf())
            assertTrue(fixture.connection.send("abc".encodeToByteArray()))
            assertTrue(fixture.connection.send("def\r".encodeToByteArray()))
            assertArrayEquals("abc".encodeToByteArray(), withTimeout(5_000) { fixture.runtime.inputs.receive() })
            assertArrayEquals("def\r".encodeToByteArray(), withTimeout(5_000) { fixture.runtime.inputs.receive() })
            assertTrue(fixture.runtime.connections.tryReceive().isFailure)

            fixture.store.watch("fixture", false)
            fixture.connection.park()
            assertEquals(Ffi.STALE_SUBSCRIPTION, install(first))
        }
    }

    @Test
    fun terminalKeysAndReturnTakeOneOrderedPathWithoutInterceptingTheSoftKeyboardOrBack() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(link))
            fixture.runtime.succeed(link)
            val instrumentation = InstrumentationRegistry.getInstrumentation()
            instrumentation.runOnMainSync {
                val view = TerminalView(instrumentation.targetContext, fixture.connection, fixture.scope)
                assertFalse(view.dispatch(KeyEvent.KEYCODE_BACK))
                assertFalse(view.dispatch(KeyEvent.KEYCODE_ENTER, KeyEvent.FLAG_SOFT_KEYBOARD))
                assertTrue(view.dispatch(KeyEvent.KEYCODE_A))
                assertTrue(view.dispatch(KeyEvent.KEYCODE_B))
                assertTrue(view.dispatch(KeyEvent.KEYCODE_ENTER))
            }
            for (part in listOf("a", "b", "\r")) {
                assertArrayEquals(part.encodeToByteArray(), withTimeout(5_000) { fixture.runtime.inputs.receive() })
            }
        }
    }

    @Test
    fun onlyTheReviewedPartOfAnInterruptedLineCanBePastedWithoutReturn() = runBlocking {
        Fixture().use { fixture ->
            val first = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(first))
            fixture.runtime.succeed(first)
            fixture.connection.park()
            fixture.connection.show(true)
            val second = withTimeout(5_000) { fixture.runtime.connections.receive() }
            val instrumentation = InstrumentationRegistry.getInstrumentation()
            instrumentation.runOnMainSync {
                val view = TerminalView(instrumentation.targetContext, fixture.connection, fixture.scope)
                view.dispatch(KeyEvent.KEYCODE_A)
                view.dispatch(KeyEvent.KEYCODE_B)
                assertEquals(Ffi.OK, install(second))
                fixture.runtime.succeed(second)
                fixture.connection.act()
                view.dispatch(KeyEvent.KEYCODE_C)
                view.dispatch(KeyEvent.KEYCODE_DEL)
                view.dispatch(KeyEvent.KEYCODE_D)
                view.dispatch(KeyEvent.KEYCODE_ENTER)
                view.dispatch(KeyEvent.KEYCODE_E)
                view.dispatch(KeyEvent.KEYCODE_ENTER)
            }
            val held = requireNotNull(fixture.connection.interrupted.value)
            assertEquals("abd", held.words.text.toString())
            assertFalse(fixture.connection.send("1\r".encodeToByteArray()))
            assertFalse(fixture.connection.paste(held))
            val bracketed = "\u001b[?2004h".encodeToByteArray()
            second.onData(7, ByteBuffer.allocateDirect(bracketed.size).put(bracketed).apply { flip() })
            held.reviewing = true
            held.words.edit { append("\r") }
            assertFalse(fixture.connection.paste(held))
            held.words.edit { replace(0, length, "abc") }
            assertTrue(fixture.connection.paste(held))
            assertFalse(fixture.connection.paste(held))
            assertTrue(held.words.text.isEmpty())
            fixture.connection.type("!".encodeToByteArray())
            for (part in listOf("\u001b[200~abc\u001b[201~", "!")) {
                assertArrayEquals(part.encodeToByteArray(), withTimeout(5_000) { fixture.runtime.inputs.receive() })
            }
        }
    }

    @Test
    fun anImeWordStartedOfflineStaysPrivateUntilItsReviewedPasteIsAccepted() = runBlocking {
        Fixture().use { fixture ->
            val connection = fixture.connection
            val first = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(first))
            fixture.runtime.succeed(first)
            connection.park()
            connection.show(true)
            connection.composing()
            val next = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(next))
            fixture.runtime.succeed(next)
            val text = "caf\u00e9"
            connection.type(text.encodeToByteArray(), text)
            val held = requireNotNull(connection.interrupted.value)
            assertTrue(fixture.runtime.inputs.tryReceive().isFailure)
            held.reviewing = true
            fixture.runtime.inputResult = Ffi.STALE_SUBSCRIPTION
            assertFalse(withTimeout(5_000) { connection.paste(held) })
            assertArrayEquals(text.encodeToByteArray(), fixture.runtime.inputs.tryReceive().getOrThrow())
            assertEquals(text, held.words.text.toString())
            assertFalse(held.reviewing)
            connection.retry()
            val replacement = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(replacement))
            fixture.runtime.succeed(replacement)
            assertFalse(connection.paste(held))
            assertTrue(fixture.runtime.inputs.tryReceive().isFailure)
        }
    }

    @Test
    fun aStallOnTheSameSubscriptionInvalidatesPendingKeysAndReturn() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            fixture.connection.type("first".encodeToByteArray(), "first")
            fixture.list(stalled = true)
            fixture.connection.refresh()
            fixture.list()
            fixture.connection.refresh()
            assertEquals(Ffi.OK, install(link))
            fixture.runtime.succeed(link)
            fixture.connection.type("\r".encodeToByteArray())
            val held = requireNotNull(fixture.connection.interrupted.value)
            assertTrue(held.words.text.isEmpty())
            fixture.connection.resume(held)
            fixture.connection.type("new".encodeToByteArray())
            assertArrayEquals("new".encodeToByteArray(), withTimeout(5_000) { fixture.runtime.inputs.receive() })
        }
    }

    @Test
    fun aReviewExpiresOnDisconnectAndTheTextNeverLeavesItsForegroundTerminal() = runBlocking {
        val changes = listOf<Fixture.() -> Unit>(
            { connection.show(false) },
            { connection.inputFocus(false) },
            { list(incarnation = "new") },
            { list(owner = "another-owner") },
            { list(host = "another-host") },
            { commands.setAccount("another-user", 1) }
        )
        for (change in changes) {
            Fixture().use { fixture ->
                val connection = fixture.connection
                val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
                assertEquals(Ffi.OK, install(link))
                fixture.runtime.succeed(link)
                connection.park()
                connection.show(true)
                connection.type("private".encodeToByteArray(), "private")
                val held = requireNotNull(connection.interrupted.value)
                val next = withTimeout(5_000) { fixture.runtime.connections.receive() }
                assertEquals(Ffi.OK, install(next))
                fixture.runtime.succeed(next)
                held.reviewing = true
                connection.retry()
                val live = withTimeout(5_000) { fixture.runtime.connections.receive() }
                assertEquals(Ffi.OK, install(live))
                fixture.runtime.succeed(live)
                assertFalse(connection.paste(held))
                assertEquals("private", held.words.text.toString())
                held.reviewing = true
                fixture.change()
                assertFalse(connection.paste(held))
                connection.refresh()
                assertTrue(held.words.text.isEmpty())
                assertTrue(fixture.runtime.inputs.tryReceive().isFailure)
            }
        }
    }

    @Test
    fun aRestoredSessionMustHaveTheSameOwnerAndHostBeforeItTakesTheOpenPage() {
        Fixture().use { fixture ->
            val before = fixture.session().copy(hostDeviceId = "studio")
            val next = before.copy(id = "new", restoredFrom = before.id)
            val unrelated = listOf(next.copy(ownerUserId = "other"), next.copy(hostDeviceId = "elsewhere"))
            fun replacement(sessions: List<RuntimeSession>) =
                SessionsState(sessions).replacementOf(before.id, before.ownerUserId, before.hostDeviceId)
            assertEquals(null, replacement(unrelated))
            assertEquals(next, replacement(unrelated + next))
            assertEquals(null, replacement(listOf(next.copy(hidden = true))))
        }
    }

    @Test
    fun aParkedTerminalKeepsItsScreenOnlyForTheSameSessionProcessAndOwner() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            assertEquals(Ffi.OK, install(link))
            fixture.runtime.succeed(link)

            fixture.connection.park()
            assertTrue(fixture.connection.showsKeptScreen.value)
            assertTrue(fixture.connection.keepsScreenOf(fixture.session()))
            fixture.list(owner = "someone-else")
            assertFalse(fixture.connection.keepsScreenOf(fixture.session()))
            fixture.list(incarnation = "next-process")
            assertFalse(fixture.connection.keepsScreenOf(fixture.session()))
            fixture.connection.refresh()
            assertFalse(fixture.connection.showsKeptScreen.value)
        }
    }

    private fun TerminalView.dispatch(code: Int, flags: Int = 0) = dispatchKeyEventPreIme(
        KeyEvent(0, 0, KeyEvent.ACTION_DOWN, code, 0, 0, -1, 0, flags, InputDevice.SOURCE_KEYBOARD)
    )

    private fun install(link: TerminalLink): Int {
        val context = InstrumentationRegistry.getInstrumentation().context
        val bytes = context.assets.open("visual-checkpoint.snapshot").use { it.readBytes() }
        val checkpoint = ByteBuffer.allocateDirect(bytes.size).put(bytes).apply { flip() }
        return link.onCheckpoint(7, 2, 8, false, checkpoint)
    }

    private fun applied(focus: Focus) =
        """{"type":"term.focusApplied","requestId":"${focus.requestId}"}""".encodeToByteArray()

    private class Focus(command: JsonObject) {
        val requestId = (command["requestId"] as JsonPrimitive).content
        val returning = (command["returning"] as? JsonPrimitive)?.content == "true"
    }

    private class Fixture : AutoCloseable {
        val runtime = InputRuntime()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
        val focuses = Channel<Focus>(Channel.UNLIMITED)
        private val words = AndroidWords(InstrumentationRegistry.getInstrumentation().targetContext)
        val commands = CommandSink(words).apply {
            transport = { bytes ->
                val command = RuntimeJson.parseToJsonElement(bytes.decodeToString()) as JsonObject
                if ((command["type"] as JsonPrimitive).content == "session.focus") focuses.trySend(Focus(command))
                Ffi.OK
            }
        }
        val store = SessionStore(commands)

        init {
            list()
        }

        fun list(
            incarnation: String = "fixture-process",
            owner: String = "fixture-owner",
            host: String = "fixture-host",
            stalled: Boolean = false
        ) {
            store.receive(
                RuntimeEvent.parse(
                    """
                    {"type":"sessions.snapshot","accountUserId":null,"accountEpoch":0,"sessions":[{
                    "id":"fixture","incarnationId":"$incarnation","kind":"remote","name":"Fixture",
                    "ownerUserId":"$owner","isOwner":true,"status":"running","connectionState":"connected",
                    "working":false,"attention":false,"hidden":false,"sharedWith":[],"stalled":$stalled,
                    "prompt":false,"repository":false,"hostDeviceId":"$host","hostName":"Fixture"}]}
                    """.trimIndent().encodeToByteArray()
                )
            )
        }

        fun session() = requireNotNull(store.session("fixture"))

        val connection = TerminalConnection("fixture", runtime, commands, store, scope, words).apply { show(true) }

        override fun close() {
            connection.close()
            scope.cancel()
        }
    }

    private class InputRuntime : TerminalRuntime {
        val connections = Channel<TerminalLink>(Channel.UNLIMITED)
        val inputs = Channel<ByteArray>(Channel.UNLIMITED)
        var inputResult = Ffi.OK

        @Volatile
        private var connected: TerminalLink? = null

        fun succeed(link: TerminalLink) {
            connected = link
            link.onConnectResult(Ffi.OK)
        }

        override fun connect(sessionId: String, link: TerminalLink): Int {
            connections.trySend(link)
            return Ffi.OK
        }

        override fun disconnect(sessionId: String, link: TerminalLink) {
            if (connected === link) connected = null
        }

        override fun input(sessionId: String, incarnationId: String, link: TerminalLink, bytes: ByteArray): Int {
            if (connected !== link) return Ffi.STALE_SUBSCRIPTION
            inputs.trySend(bytes.copyOf())
            return inputResult
        }
    }
}
