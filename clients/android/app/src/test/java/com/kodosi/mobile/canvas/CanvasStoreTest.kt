package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.TestWords
import com.kodosi.mobile.runtime.answer
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.testCanvasStore
import java.util.Base64
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class CanvasStoreTest {
    private val sent = SentCommands()
    private val store = testCanvasStore(sent.sink, TestScope())
    private val item = CanvasItem("file", "report.txt", "text", revision = 1, bytes = 3, changed = 0)

    @Test
    fun restartsAStaleReadWithoutMixingRevisionsAndCachesTheResult() = runTest {
        for (oldBytes in 1..2) {
            for (newBytes in 1..3) {
                val session = "terminal-$oldBytes-$newBytes"
                val reading = async(start = CoroutineStart.UNDISPATCHED) { store.content(session, item) }
                part(1, 0, "old".take(oldBytes))
                runCurrent()
                assertEquals(
                    oldBytes.toString(),
                    sent.last("canvas.request")["request"]!!.jsonObject["offset"].toString()
                )
                sent.reply("canvas.request", """"answer":{"answer":"stale","revision":2}""")
                runCurrent()
                val restarted = sent.last("canvas.request")["request"]!!.jsonObject
                assertEquals("0", restarted["offset"].toString())
                assertEquals("2", restarted["revision"].toString())
                part(2, 0, "new".take(newBytes))
                if (newBytes < 3) {
                    runCurrent()
                    part(2, newBytes, "new".drop(newBytes))
                }
                assertEquals("new", reading.await().decodeToString())
                val count = sent.commands.size
                assertEquals("new", store.content(session, item.copy(revision = 2)).decodeToString())
                assertEquals(count, sent.commands.size)
            }
        }
    }

    @Test
    fun rejectsAPartForAnotherFile() = runTest {
        val reading = async(start = CoroutineStart.UNDISPATCHED) {
            runCatching { store.content("terminal", item) }
        }
        part(1, 0, "new", key = "other")
        assertEquals(TestWords.didNotWork, reading.await().exceptionOrNull()?.message)
    }

    @Test
    fun afterTheAppFallsBehindAnOpenPipeAndAPipeWhoseAnswerWentMissingBothStartAgain() = runTest {
        val links = DocumentLinks(sent.sink, backgroundScope)
        val open = links.link("terminal", "browser")
        val opening = async(start = CoroutineStart.UNDISPATCHED) { open.open() }
        val first = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        opening.await()
        links.receive(event("document.opened", """"pipe":"$first""""))
        val waiting = links.link("other", "browser")
        val registering = async(start = CoroutineStart.UNDISPATCHED) { waiting.open() }
        val second = sent.last("document.open").string("pipe")
        val unanswered = sent.last("document.open").string("requestId")
        sent.commands.clear()

        sent.sink.abandonPending()
        links.renewAfterLoss()
        links.receive(event("document.opened", """"pipe":"$second""""))
        assertFalse(waiting.send(byteArrayOf(1)))
        runCurrent()

        val registrations = sent.commands.filter { it.string("type") == "document.open" }
        assertEquals(2, registrations.size)
        for (next in registrations) {
            val id = next.string("requestId")
            assertEquals(CommandSink.Delivery.CALLER, sent.sink.receive(answer("document.result", id, "document.open")))
            links.receive(event("document.opened", """"pipe":"${next.string("pipe")}""""))
        }
        val late = answer("document.result", unanswered, "document.open")
        assertEquals(CommandSink.Delivery.CALLER, sent.sink.receive(late))
        registering.await()
        for (pipe in listOf(first, second)) links.receive(event("document.closed", """"pipe":"$pipe""""))
        assertTrue(open.send(byteArrayOf(2)))
        assertTrue(waiting.send(byteArrayOf(3)))
    }

    private fun part(revision: Long, offset: Int, bytes: String, key: String = "file") {
        val encoded = Base64.getEncoder().encodeToString(bytes.encodeToByteArray())
        sent.reply(
            "canvas.request",
            """"answer":{"answer":"part","key":"$key","revision":$revision,"offset":$offset,"total":3,"data":"$encoded"}"""
        )
    }
}
