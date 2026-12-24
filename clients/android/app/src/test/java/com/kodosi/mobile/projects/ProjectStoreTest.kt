package com.kodosi.mobile.projects

import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import com.kodosi.mobile.chat.UnsentWords
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.pieces
import com.kodosi.mobile.runtime.refusal
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.testDraftRule
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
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
        projects.receive(event("project.earlier", history))
        sent.reply("project.act", "")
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
        sent.sink.receive(refusal(id, "project.act", "Late"))
        testScheduler.runCurrent()
        assertEquals("Second", draft.pending?.text)
        assertEquals(listOf("First"), projects.state.value.snapshots["team"]?.messages?.map { it.text })
    }

    @Test
    fun aLostAnswerPreservesBothDraftsAndAnAccountChangeKeepsNeither() = runTest {
        UnsentWords.rule = ::testDraftRule
        val sent = SentCommands()
        val projects = ProjectStore(sent.sink, backgroundScope)
        projects.reset("owner")
        fun kept() = (sent.last("draft.save")["draft"] as JsonObject).string("text")
        val draft = projects.draft("team")
        sent.reply("draft.read", """"draft":{"text":""}""")
        testScheduler.runCurrent()
        draft.words.setTextAndPlaceCursorAtEnd("First")
        projects.post("team")
        assertEquals("the engine keeps a message until it is posted", "First", kept())
        draft.words.edit { append("Next") }
        sent.sink.abandonPending()
        testScheduler.runCurrent()
        assertEquals(pieces("First", "Next"), draft.words.text.toString())
        assertEquals(pieces("First", "Next"), kept())
        projects.reset("another")
        assertTrue(projects.draft("team").words.text.isEmpty())
    }
}
