package com.kodosi.mobile.runtime

import com.kodosi.mobile.BuildConfig.KODOSI_FFI_BUSY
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

    @Test
    fun aFrameOfAnOldPipeGoesToNobodyOnceAnotherIsOpen() = scope.runTest {
        val links = PipeLinks(sent.sink, scope)
        val link = links.link("terminal", "file")
        val frames = mutableListOf<String>()
        link.onFrame = { frames += it.decodeToString() }
        fun frame(pipe: String, text: String) = links.receive(pipe, text.encodeToByteArray())
        val old = open(link)
        opened(link, old)
        frame(old, "first")

        val current = open(link)
        opened(link, current)
        frame(old, "old")
        frame(current, "new")
        assertEquals(listOf("first", "new"), frames)
    }

    @Test
    fun aFrameThatTheRuntimeDidNotTakeOpensThePipeAgain() = scope.runTest {
        val link = PipeLinks(sent.sink, scope).link("terminal", "file")
        val news = mutableListOf<PipeLink.News>()
        val reply = "reply".encodeToByteArray()
        assertFalse(link.send(reply))
        val pipe = open(link)
        assertFalse(link.send(reply))
        opened(link, pipe)
        assertTrue(link.send(reply))
        assertEquals("reply", sent.last("frame").string("data"))
        link.onNews = { news += it }
        val taken = sent.sink.frames
        sent.sink.frames = { _, _ -> KODOSI_FFI_BUSY }
        assertFalse(link.send(reply, motion = true))
        assertEquals(emptyList<PipeLink.News>(), news)
        assertFalse(link.send(reply))
        sent.sink.frames = taken
        assertEquals(listOf("pipe.close", "pipe.open"), sent.types.takeLast(2))
        assertEquals(pipe, sent.last("pipe.close").string("pipe"))
        assertFalse(link.send(reply))
        val fresh = sent.last("pipe.open").string("pipe")
        sent.reply("pipe.open")
        opened(link, fresh)
        assertTrue(link.send(reply))
        assertEquals(listOf(PipeLink.News.Lost(null), PipeLink.News.Open), news)
        assertEquals(fresh, sent.last("frame").string("pipe"))
    }

    private suspend fun TestScope.open(link: PipeLink): String {
        val opening = async(start = CoroutineStart.UNDISPATCHED) { link.open() }
        val pipe = sent.last("pipe.open").string("pipe")
        sent.reply("pipe.open")
        opening.await()
        return pipe
    }

    private fun opened(link: PipeLink, pipe: String) {
        link.receive(event("pipe.opened", """"pipe":"$pipe""""))
    }
}
