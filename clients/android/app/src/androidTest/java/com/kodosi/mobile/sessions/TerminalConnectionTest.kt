package com.kodosi.mobile.sessions

import android.view.InputDevice
import android.view.KeyEvent
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.Ffi
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.ScreenReport
import com.kodosi.mobile.runtime.TerminalLink
import com.kodosi.mobile.runtime.TerminalRuntime
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.terminal.TerminalConnection
import com.kodosi.mobile.terminal.TerminalView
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
            val link = fixture.live()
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
            fixture.receives("first")
            fixture.receives("second")
            assertTrue(fixture.connection.send("third".encodeToByteArray()))
            fixture.receives("third")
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
    fun clipboardConsentAppliesOnceToTheSameFocusedTerminal() = runBlocking {
        Fixture().use { fixture ->
            val link = fixture.live()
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
            val first = fixture.live()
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
            fixture.receives("typed")
        }
    }

    @Test
    fun canvasKeepsTheSameLiveTerminalWithoutAcceptingBackgroundTyping() = runBlocking {
        Fixture().use { fixture ->
            val first = fixture.live()
            fixture.store.watch("fixture", true)
            fixture.connection.park()
            assertFalse(fixture.connection.send("covered".encodeToByteArray()))
            fixture.connection.show(true)
            fixture.connection.type(byteArrayOf())
            assertTrue(fixture.connection.send("abc".encodeToByteArray()))
            assertTrue(fixture.connection.send("def\r".encodeToByteArray()))
            fixture.receives("abc")
            fixture.receives("def\r")
            assertTrue(fixture.runtime.connections.tryReceive().isFailure)

            fixture.store.watch("fixture", false)
            fixture.connection.park()
            assertEquals(Ffi.STALE_SUBSCRIPTION, install(first))
        }
    }

    @Test
    fun terminalKeysAndReturnTakeOneOrderedPathWithoutInterceptingTheSoftKeyboardOrBack() = runBlocking {
        Fixture().use { fixture ->
            val link = fixture.live()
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
                fixture.receives(part)
            }
        }
    }

    @Test
    fun onlyTheReviewedPartOfAnInterruptedLineCanBePastedWithoutReturn() = runBlocking {
        Fixture().use { fixture ->
            val first = fixture.live()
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
                fixture.receives(part)
            }
        }
    }

    @Test
    fun anImeWordStartedOfflineStaysPrivateUntilItsReviewedPasteIsAccepted() = runBlocking {
        Fixture().use { fixture ->
            val connection = fixture.connection
            val first = fixture.live()
            connection.park()
            connection.show(true)
            connection.composing()
            val next = fixture.live()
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
            val replacement = fixture.live()
            assertFalse(connection.paste(held))
            assertTrue(fixture.runtime.inputs.tryReceive().isFailure)
        }
    }

    @Test
    fun aLongLossOnTheSameSubscriptionInvalidatesPendingKeysAndReturn() = runBlocking {
        Fixture().use { fixture ->
            val link = withTimeout(5_000) { fixture.runtime.connections.receive() }
            fixture.connection.type("first".encodeToByteArray(), "first")
            fixture.list(lost = true)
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
            fixture.receives("new")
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
                val link = fixture.live()
                connection.park()
                connection.show(true)
                connection.type("private".encodeToByteArray(), "private")
                val held = requireNotNull(connection.interrupted.value)
                val next = fixture.live()
                held.reviewing = true
                connection.retry()
                val live = fixture.live()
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

    private fun TerminalView.dispatch(code: Int, flags: Int = 0) = dispatchKeyEventPreIme(
        KeyEvent(0, 0, KeyEvent.ACTION_DOWN, code, 0, 0, -1, 0, flags, InputDevice.SOURCE_KEYBOARD)
    )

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
        private val words = Words(InstrumentationRegistry.getInstrumentation().targetContext::getString)
        val commands = CommandSink(words).apply {
            transport = { bytes ->
                val command = RuntimeJson.parseToJsonElement(bytes.decodeToString()) as JsonObject
                if ((command["type"] as JsonPrimitive).content == "session.focus") focuses.trySend(Focus(command))
                Ffi.OK
            }
        }
        val store = SessionStore(commands, ScreenReport(commands))

        init {
            list()
        }

        fun list(
            incarnation: String = "fixture-process",
            owner: String = "fixture-owner",
            host: String = "fixture-host",
            lost: Boolean = false
        ) {
            store.receive(
                RuntimeEvent.parse(
                    """
                    {"type":"sessions.snapshot","accountUserId":null,"accountEpoch":0,"complete":true,"computers":[],"sessions":[{
                    "id":"fixture","incarnationId":"$incarnation","kind":"remote","name":"Fixture",
                    "ownerUserId":"$owner","isOwner":true,"status":"${if (lost) "reconnecting" else "running"}",
                    "connectionState":"connected","working":false,"attention":false,"hidden":false,"sharedWith":[],
                    "hostDeviceId":"$host","hostName":"Fixture",
                    "isConnected":true,"canOpen":true,"canControl":${!lost}}]}
                    """.trimIndent().encodeToByteArray()
                )
            )
        }

        fun session() = requireNotNull(store.session("fixture"))

        /** The next connection, with its screen, ready for input. */
        suspend fun live(): TerminalLink {
            val link = withTimeout(5_000) { runtime.connections.receive() }
            assertEquals(Ffi.OK, install(link))
            runtime.succeed(link)
            return link
        }

        suspend fun receives(words: String) =
            assertArrayEquals(words.encodeToByteArray(), withTimeout(5_000) { runtime.inputs.receive() })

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

private fun install(link: TerminalLink): Int {
    val context = InstrumentationRegistry.getInstrumentation().context
    val bytes = context.assets.open("visual-checkpoint.snapshot").use { it.readBytes() }
    val checkpoint = ByteBuffer.allocateDirect(bytes.size).put(bytes).apply { flip() }
    return link.onCheckpoint(7, 2, 8, false, checkpoint)
}
