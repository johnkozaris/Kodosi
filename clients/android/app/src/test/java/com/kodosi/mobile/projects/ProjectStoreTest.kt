package com.kodosi.mobile.projects

import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.answer
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.string
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ProjectStoreTest {
    @Test
    fun aPartialListKeepsTheChatButLeavingRetiresOldReadsEvenAfterRejoining() = runTest {
        val sent = SentCommands()
        val projects = ProjectStore(sent.sink, backgroundScope)
        val team = """{"id":"team","name":"Team","ownerUserId":"owner"}"""
        val joined = event("projects.snapshot", """"projects":[$team],"invitations":[]""")
        val history = """"content":{"projectId":"team","clearedPosition":8}"""
        projects.receive(joined)
        projects.receive(event("project.snapshot", history))
        projects.draft("team").words.setTextAndPlaceCursorAtEnd("Keep me")
        launch { projects.open("team") }
        launch { projects.read("team", 9) }
        testScheduler.runCurrent()

        val empty = """"projects":[],"invitations":[]"""
        projects.receive(event("projects.snapshot", """$empty,"projectsTruncated":true"""))
        assertTrue("team" in projects.state.value.snapshots)
        projects.receive(event("projects.snapshot", """$empty,"invitationsTruncated":true"""))
        projects.receive(event("project.snapshot", history))
        projects.receive(joined)
        projects.receive(sent.reply("project.open", """"project":$team,"members":[]"""))
        projects.receive(sent.reply("project.act", history))
        testScheduler.runCurrent()
        assertNull(projects.state.value.snapshots["team"])
        assertNull(projects.state.value.details["team"])
        assertEquals("Keep me", projects.draft("team").words.text.toString())
    }

    @Test
    fun anEchoAndALateReplyCannotClearTheNextPost() = runTest {
        val sent = SentCommands()
        val projects = ProjectStore(sent.sink, backgroundScope)
        projects.reset("owner")
        val draft = projects.draft("team")
        draft.words.setTextAndPlaceCursorAtEnd("First")
        projects.post("team")
        val id = sent.last("project.act").string("requestId")
        assertTrue(draft.words.text.isEmpty())
        assertEquals(id, draft.pending?.id)
        draft.words.edit { append("Second") }
        val message = """
            {"id":"$id","position":1,"authorId":"owner","authorName":"Jo",
             "text":"First","createdAt":"2026-12-15T09:30:00Z"}
        """
        projects.receive(event("project.snapshot", """"content":{"projectId":"team","messages":[$message]}"""))
        assertNull(draft.pending)
        projects.post("team")
        sent.sink.receive(answer("project.error", id, "project.act", """"message":"Late""""))
        testScheduler.runCurrent()
        assertEquals("Second", draft.pending?.text)
        assertEquals(listOf("First"), projects.state.value.snapshots["team"]?.messages?.map { it.text })
    }

    @Test
    fun aLostAnswerPreservesBothDraftsAndAnAccountChangeKeepsNeither() = runTest {
        val sent = SentCommands()
        val projects = ProjectStore(sent.sink, backgroundScope)
        projects.reset("owner")
        val draft = projects.draft("team")
        val original = "  First\nmessage"
        draft.words.setTextAndPlaceCursorAtEnd(original)
        projects.post("team")
        draft.words.edit { append("Next") }
        sent.sink.abandonPending()
        testScheduler.runCurrent()
        assertEquals("Next", draft.words.text.toString())
        assertEquals(original, draft.returned)
        draft.resolve(restore = true)
        assertEquals("$original\nNext", draft.words.text.toString())
        projects.reset("another")
        assertTrue(projects.draft("team").words.text.isEmpty())
    }
}
