package com.kodosi.mobile.runtime

import com.kodosi.mobile.ActivityReport
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class CommandSinkTest {
    private val sent = SentCommands()
    private val sink = sent.sink

    @Test
    fun aBusyWakeRetiresTheBackgroundRequestAndRetriesForTheCurrentAccount() = runTest {
        val lifecycle = ActivityReport("app.lifecycle", sink, this)
        sent.result = Ffi.BUSY
        lifecycle.report("background")
        lifecycle.report("foreground")
        sent.result = Ffi.OK
        val send = checkNotNull(sink.transport)
        sink.transport = { bytes ->
            val result = send(bytes)
            if (sink.accountUserId == null) sink.setAccount("ana", 1) else sent.reply("app.lifecycle")
            result
        }
        testScheduler.advanceUntilIdle()
        lifecycle.report("foreground")
        assertEquals(
            listOf("background", "foreground", "foreground", "foreground"),
            sent.commands.map { it.string("state") }
        )
        assertEquals("ana", sent.last("app.lifecycle").string("accountUserId"))
    }

    @Test
    fun aRequestWhoseAnswerTheAppDroppedCannotTellAndItsLateAnswerReachesNobody() = runTest {
        val pending = async(start = CoroutineStart.UNDISPATCHED) { runCatching { sink.request("project.create") } }
        val requestId = sent.last("project.create").string("requestId")

        sink.abandonPending()
        assertEquals(TestWords.outcomeUnknown, pending.await().exceptionOrNull()?.message)
        assertTrue(sink.receive(refusal(requestId, "project.create", "The name is taken.")))
    }

    @Test
    fun anotherAccountEndsTheRequestsOfTheLastOne() = runTest {
        sink.setAccount("ana", 1)
        val pending = async(start = CoroutineStart.UNDISPATCHED) { runCatching { sink.request("session.openRemote") } }

        sink.setAccount("bo", 2)
        assertEquals(TestWords.accountChanged, pending.await().exceptionOrNull()?.message)
    }

    @Test
    fun aRequestTheOwnerRefusedEndsAsRefusedSoNoOneReportsIt() = runTest {
        val pending = async(start = CoroutineStart.UNDISPATCHED) { runCatching { sink.request("session.share") } }
        val requestId = sent.last("session.share").string("requestId")

        sink.receive(refusal(requestId, "session.share", "You did not allow this.", "declined"))
        assertTrue(pending.await().exceptionOrNull() is Refused)
    }

    @Test
    fun aPasteThatNeverLeftSaysWhy() = runTest {
        val pending = async(start = CoroutineStart.UNDISPATCHED) { runCatching { sink.request("session.paste") } }
        val requestId = sent.last("session.paste").string("requestId")

        sink.receive(refusal(requestId, "session.paste", "Send this in a moment.", "notSent"))
        val failure = pending.await().exceptionOrNull()
        assertTrue(failure is NotSent)
        assertEquals("Send this in a moment.", failure?.message)
    }
}
