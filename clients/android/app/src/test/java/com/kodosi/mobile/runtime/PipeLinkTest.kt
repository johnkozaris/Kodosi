package com.kodosi.mobile.runtime

import com.kodosi.mobile.BuildConfig.KODOSI_FFI_BUSY
import java.util.Base64
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PipeLinkTest {
    private val sent = SentCommands()
    private val scope = TestScope()
    private val link = PipeLink(sent.sink, scope, "terminal", "file", onClose = {})

    @Test
    fun deliversACompleteFrameOnceThePipeOpensAndIgnoresTheOldPipeAfterAnotherOpen() = scope.runTest {
        val frames = mutableListOf<String>()
        link.onFrame = { frames += it.decodeToString() }
        val old = open()
        frame(old, 0, false, "early")
        opened(old)
        frame(old, 0, true, "a")
        assertEquals(emptyList<String>(), frames)
        frame(old, 1, false, "b")
        assertEquals(listOf("ab"), frames)

        val current = open()
        opened(current)
        frame(old, 2, false, "old")
        frame(current, 0, false, "new")
        assertEquals(listOf("ab", "new"), frames)
    }

    @Test
    fun aSequenceGapOpensThePipeAgainAndThePartsOnTheirWayGoNowhere() = scope.runTest {
        val news = mutableListOf<PipeLink.News>()
        val frames = mutableListOf<String>()
        link.onNews = { news += it }
        link.onFrame = { frames += it.decodeToString() }
        val pipe = open()
        opened(pipe)
        frame(pipe, 0, true, "a")
        frame(pipe, 2, false, "b")
        assertEquals(listOf("pipe.close", "pipe.open"), sent.types.takeLast(2))
        assertEquals(pipe, sent.last("pipe.close").string("pipe"))
        val fresh = sent.last("pipe.open").string("pipe")
        frame(pipe, 3, false, "late")
        sent.reply("pipe.open")
        opened(fresh)
        frame(pipe, 0, false, "stale snapshot")
        link.receive(event("pipe.closed", """"pipe":"$pipe""""))
        frame(fresh, 0, false, "again")
        assertEquals(listOf("again"), frames)
        assertEquals(listOf(PipeLink.News.Open, PipeLink.News.Lost(null), PipeLink.News.Open), news)
    }

    @Test
    fun onlyReportsSuccessForAnOpenPipeThatAcceptedEveryPart() = scope.runTest {
        val reply = "reply".encodeToByteArray()
        assertFalse(link.send(reply))
        val pipe = open()
        assertFalse(link.send(reply))
        opened(pipe)
        assertTrue(link.send(ByteArray(256 * 1024 + 1)))
        assertEquals(2, sent.types.count { it == "pipe.send" })
        val news = mutableListOf<PipeLink.News>()
        link.onNews = { news += it }
        sent.result = KODOSI_FFI_BUSY
        assertFalse(link.send(reply))
        assertEquals(PipeLink.News.Closed(failed = true), news.last())
        assertFalse(link.send(reply))
        assertEquals(3, sent.types.count { it == "pipe.send" })
    }

    private suspend fun TestScope.open(): String {
        val opening = async(start = CoroutineStart.UNDISPATCHED) { link.open() }
        val pipe = sent.last("pipe.open").string("pipe")
        sent.reply("pipe.open")
        opening.await()
        return pipe
    }

    private fun opened(pipe: String) {
        link.receive(event("pipe.opened", """"pipe":"$pipe""""))
    }

    private fun frame(pipe: String, sequence: Int, more: Boolean, text: String) {
        val data = Base64.getEncoder().encodeToString(text.encodeToByteArray())
        link.receive(
            event("pipe.frame", """"pipe":"$pipe","sequence":$sequence,"more":$more,"data":"$data"""")
        )
    }
}
