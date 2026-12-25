package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.TestWords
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
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class CanvasStoreTest {
    private val sent = SentCommands()
    private val store = testCanvasStore(sent.sink, TestScope())
    private val item = CanvasItem("file", "report.txt", "text", revision = 1, bytes = 3, changed = 0)

    @Test
    fun restartsAStaleReadWithoutMixingRevisionsAndCachesTheResult() = runTest {
        val reading = async(start = CoroutineStart.UNDISPATCHED) { store.content("terminal", item) }
        part(1, 0, "ol")
        runCurrent()
        assertEquals("2", request()["offset"].toString())
        sent.reply("canvas.request", """"answer":{"answer":"stale","revision":2}""")
        runCurrent()
        assertEquals(listOf("0", "2"), listOf("offset", "revision").map { request()[it].toString() })
        part(2, 0, "n")
        runCurrent()
        part(2, 1, "ew")
        assertEquals("new", reading.await().decodeToString())
        val count = sent.commands.size
        assertEquals("new", store.content("terminal", item.copy(revision = 2)).decodeToString())
        assertEquals(count, sent.commands.size)
    }

    @Test
    fun rejectsAPartForAnotherFile() = runTest {
        val reading = async(start = CoroutineStart.UNDISPATCHED) {
            runCatching { store.content("terminal", item) }
        }
        part(1, 0, "new", key = "other")
        assertEquals(TestWords.didNotWork, reading.await().exceptionOrNull()?.message)
    }

    private fun request() = sent.last("canvas.request").getValue("request").jsonObject

    private fun part(revision: Long, offset: Int, bytes: String, key: String = "file") {
        val encoded = Base64.getEncoder().encodeToString(bytes.encodeToByteArray())
        sent.reply(
            "canvas.request",
            """"answer":{"answer":"part","key":"$key","revision":$revision,"offset":$offset,"total":3,"data":"$encoded"}"""
        )
    }
}
