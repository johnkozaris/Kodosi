package com.kodosi.mobile.runtime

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
        val requestId = sent.last("session.openRemote").string("requestId")

        sink.setAccount("bo", 2)
        assertEquals(TestWords.accountChanged, pending.await().exceptionOrNull()?.message)
        assertTrue(sink.receive(refusal(requestId, "session.openRemote", "The session or the account changed.")))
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
