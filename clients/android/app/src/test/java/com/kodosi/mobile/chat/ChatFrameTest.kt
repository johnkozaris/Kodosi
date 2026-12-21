package com.kodosi.mobile.chat

import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.snapshots.Snapshot
import com.kodosi.mobile.runtime.Ffi
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.answer
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.testChatStore
import java.util.Base64
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ChatFrameTest {
    private fun TestScope.openChat(sent: SentCommands): SessionChat {
        val store = testChatStore(sent.sink, backgroundScope)
        val chat = store.chat("session")
        backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { chat.watch() }
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        store.links.receive(event("document.opened", """"pipe":"$pipe""""))
        return chat
    }

    private fun SentCommands.action(): JsonObject {
        val bytes = Base64.getDecoder().decode(last("document.send").string("data"))
        return RuntimeJson.parseToJsonElement(bytes.decodeToString()).jsonObject
    }

    @Test
    fun aClosingQuestionCannotOverwriteASavedMessageThatIsStillLoading() = runTest {
        val sent = SentCommands()
        val chat = testChatStore(sent.sink, backgroundScope).chat("session")
        fun show(asking: Boolean, key: String? = "ab") {
            val ask = if (asking) """{"id":"a","body":{"kind":"plan","text":"Review","choices":["go"]}}""" else ""
            val facts = key?.let { """"draftKey":"${it.repeat(32)}"""" }.orEmpty()
            chat.receive(
                """{"snapshot":{"destination":"same","revision":1,"state":"idle",
                    "facts":{$facts},"items":[],"asks":[$ask]}}""".encodeToByteArray()
            )
            testScheduler.runCurrent()
        }
        val saved = """"draft":{"text":"/plan\n  later","literal":true}"""
        show(true, key = null)
        chat.field().setTextAndPlaceCursorAtEnd("Unfinished answer")
        show(false)
        assertEquals(listOf("chat.draft"), sent.types)
        sent.reply("chat.draft", saved)
        testScheduler.runCurrent()
        show(true)
        chat.write("from Notes")
        assertTrue(chat.field().text.isEmpty())
        show(false)
        assertEquals("/plan\n  later Unfinished answer from Notes", chat.field().text.toString())
        assertTrue(chat.literalDraft)
        show(true, key = "cd")
        chat.field().setTextAndPlaceCursorAtEnd("Keep these words")
        show(false, key = "cd")
        sent.reply("chat.draft")
        testScheduler.runCurrent()
        assertEquals("Keep these words", chat.field().text.toString())
        show(false, key = "ef")
        chat.draft.setTextAndPlaceCursorAtEnd("Newer")
        sent.reply("chat.draft", saved)
        testScheduler.runCurrent()
        assertEquals("Newer", chat.draft.text.toString())
        assertTrue(!chat.literalDraft)
        show(true, key = "ad")
        chat.field().setTextAndPlaceCursorAtEnd("/check first")
        show(false, key = "ad")
        val before = sent.types
        val read = sent.last("chat.draft").string("requestId")
        sent.sink.receive(answer("chat.error", read, "chat.draft", """"message":"Unavailable""""))
        testScheduler.runCurrent()
        assertEquals("/check first", chat.draft.text.toString())
        assertTrue(chat.literalDraft)
        assertEquals(before, sent.types)

        show(false, key = "fa")
        val missing = sent.last("chat.draft").string("requestId")
        sent.sink.receive(answer("chat.error", missing, "chat.draft", """"message":"Unavailable""""))
        testScheduler.runCurrent()
        show(false, key = "fa")
        sent.reply("chat.draft", saved)
        testScheduler.runCurrent()
        assertEquals("/plan\n  later", chat.draft.text.toString())

        // Words that wait for the stored draft are kept when a message is typed before it comes.
        show(true, key = "ba")
        chat.field().setTextAndPlaceCursorAtEnd("Unfinished answer")
        show(false, key = "ba")
        chat.draft.setTextAndPlaceCursorAtEnd("Typed first")
        // Nothing draws in this test, so the typed text is announced by hand.
        Snapshot.sendApplyNotifications()
        testScheduler.runCurrent()
        assertEquals("Typed first Unfinished answer", chat.draft.text.toString())
        sent.reply("chat.draft", saved)
        testScheduler.runCurrent()
        assertEquals("Typed first Unfinished answer", chat.draft.text.toString())

        val reset = """{"update":{"revision":2,"changes":[{"change":"reset","destination":"again"}]}}"""
        show(true, key = "bc")
        chat.field().setTextAndPlaceCursorAtEnd("Still editing")
        chat.receive(reset.encodeToByteArray())
        sent.reply("chat.draft", saved)
        testScheduler.runCurrent()
        assertEquals("/plan\n  later Still editing", chat.field().text.toString())
        show(true, key = "de")
        chat.field().setTextAndPlaceCursorAtEnd("Only in the previous conversation")
        chat.receive(reset.encodeToByteArray())
        show(false, key = "ef")
        val append = sent.last("chat.appendDraft")
        assertEquals("de".repeat(32), append.string("key"))
        assertEquals("Only in the previous conversation", append.string("text"))
        assertTrue(chat.field().text.isEmpty() && "document.send" !in sent.types)
    }

    @Test
    fun lateSpeechFollowsTheOriginalDraftAndNeverSendsToAReplacementConversation() = runTest {
        val sent = SentCommands()
        val chat = openChat(sent)
        val first = "ab".repeat(32)
        val second = "cd".repeat(32)
        fun show(destination: String, key: String) {
            chat.receive(
                """{"snapshot":{"destination":"$destination","revision":1,"state":"idle",
                    "facts":{"draftKey":"$key"},"items":[]}}""".encodeToByteArray()
            )
            testScheduler.runCurrent()
        }
        show("one", first)
        val target = checkNotNull(chat.view.value.target)
        show("reconnected", first)
        assertTrue(!chat.submit(target))
        chat.keep("more", target)
        assertTrue("chat.saveDraft" !in sent.types)
        show("resumed", first)
        sent.reply("chat.draft", """"draft":{"text":"Write"}""")
        testScheduler.runCurrent()
        assertEquals("Write more", chat.draft.text.toString())

        val resumed = checkNotNull(chat.view.value.target)
        show("two", second)
        chat.draft.setTextAndPlaceCursorAtEnd("Different conversation")
        chat.keep("Last words", resumed)
        val append = sent.last("chat.appendDraft")
        assertEquals(first, append.string("key"))
        assertEquals("Last words", append.string("text"))
        assertEquals("Different conversation", chat.draft.text.toString())
        chat.close()
        chat.keep("After sign-out", resumed)
        assertEquals(1, sent.types.count { it == "chat.appendDraft" })
        assertTrue("chat.send" !in sent.types)
    }

    @Test
    fun discardedSpeechPreviewsCannotReplaceConfirmedWords() {
        val words = HeardWords(settled = "Confirmed").hearing("guess")
        for (final in listOf("", "…")) {
            assertEquals("Confirmed", words.settling(final, requireFinal = true).message)
        }
    }

    @Test
    fun unfinishedAnswersSurviveReopeningOnlyTheirOriginalForm() = runTest {
        val store = testChatStore(SentCommands().sink, backgroundScope)
        val chat = store.chat("session")
        fun show(destination: String = "one", title: String = "Where?"): QuestionDraft {
            chat.receive(
                """{"snapshot":{"destination":"$destination","revision":1,"state":"asking","facts":{},
                    "items":[{"id":"a","at":1,"body":{"kind":"text","text":"Hi","live":true}}],"asks":[
                    {"id":"form","body":{"kind":"question","questions":[
                        {"question":"$title","options":[]},{"question":"Route","optional":true,"options":[{"label":"Rail"}]}
                    ]}}
                ]}}""".encodeToByteArray()
            )
            return requireNotNull(chat.view.value.reply?.form)
        }
        val draft = show()
        draft.fields[0]!!.setTextAndPlaceCursorAtEnd(" ")
        assertTrue(!draft.complete)
        draft.fields[0]!!.setTextAndPlaceCursorAtEnd(" Zürich 🚃 ")
        assertTrue(draft.complete)
        assertEquals(ChatAnswer.Answers(listOf(listOf("Zürich 🚃"), emptyList())), draft.answers())
        draft.picked[1] = listOf("Rail")
        chat.write("Keep this draft")
        store.releaseIdleHistory()
        assertTrue(chat.view.value.items.isEmpty())
        assertNull(chat.writing("a"))
        assertEquals("Keep this draft", chat.draft.text.toString())
        val restored = show()
        assertTrue(restored.complete)
        assertEquals(ChatAnswer.Answers(listOf(listOf("Zürich 🚃"), listOf("Rail"))), restored.answers())
        val next = show(title = "When?")
        assertTrue(next.fields[0]!!.text.isEmpty() && next.picked.isEmpty())
        next.fields[0]!!.setTextAndPlaceCursorAtEnd("Tomorrow")
        assertTrue(show("two", "When?").fields[0]!!.text.isEmpty())
    }

    @Test
    fun settlingSpeechAndLateSendTapsCannotAnswerAReplacementQuestion() = runTest {
        val sent = SentCommands()
        val chat = openChat(sent)

        fun question(id: String) {
            chat.receive(
                """{"snapshot":{"destination":"one","revision":1,"state":"asking","facts":{},"items":[],"asks":[
                    {"id":"$id","body":{"kind":"plan","text":"$id","choices":["go"]}}
                ]}}""".encodeToByteArray()
            )
        }
        question("first")
        val target = chat.view.value.target
        question("second")
        chat.keep("keep original", target)
        assertTrue(!chat.submit(target))
        assertEquals("keep original", chat.draft.text.toString())
        assertEquals("second", chat.view.value.question?.id)
        chat.receive(
            """{"snapshot":{"destination":"two","revision":1,"state":"idle","facts":{},"items":[]}}"""
                .encodeToByteArray()
        )
        chat.draft.setTextAndPlaceCursorAtEnd("new conversation")
        chat.keep("late speech", target)
        assertEquals("new conversation", chat.draft.text.toString())
        assertEquals(listOf("document.open"), sent.types)
    }

    @Test
    fun closingBeforeTheFirstSnapshotOffersOneRetryWithoutLosingTheDraft() = runTest {
        val sent = SentCommands()
        val store = testChatStore(sent.sink, backgroundScope)
        val chat = store.chat("session")
        backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { chat.watch() }
        val old = sent.last("document.open").string("pipe")
        chat.draft.setTextAndPlaceCursorAtEnd("keep this")
        store.links.receive(event("document.closed", """"pipe":"$old""""))
        assertTrue(chat.view.value.canReopen)
        chat.reopen()
        chat.reopen()
        val current = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        store.links.receive(event("document.closed", """"pipe":"$old""""))
        assertTrue(current != old && !chat.view.value.canReopen)
        assertEquals(2, sent.types.count { it == "document.open" })
        assertEquals("keep this", chat.draft.text.toString())
    }

    @Test
    fun aSendKeepsTheConversationAtSubmitEvenIfThePipeResetsBeforeDispatch() = runTest {
        val sent = SentCommands()
        val chat = openChat(sent)
        val first = "01927cb7-97ae-727d-a720-751ee686bbc3"
        val second = "01927cb7-97ae-727d-a720-751ee686bbc4"
        chat.receive(
            """{"snapshot":{"destination":"$first","revision":1,"state":"idle","facts":{},"items":[]}}"""
                .encodeToByteArray()
        )
        chat.draft.setTextAndPlaceCursorAtEnd("First")
        assertTrue(chat.submit(ChatTarget(first)))
        chat.receive(
            """{"update":{"revision":2,"changes":[{"change":"reset","destination":"$second"}]}}""".encodeToByteArray()
        )
        testScheduler.runCurrent()
        val request = sent.last("chat.send")
        assertEquals(first, request.string("destination"))
        val requestId = request.string("requestId")
        sent.sink.receive(
            answer("chat.error", requestId, "chat.send", """"message":"Conversation changed","refused":true""")
        )
        testScheduler.runCurrent()
        assertEquals("First", chat.draft.text.toString())
        assertEquals("Conversation changed", chat.unsent.value)
        assertTrue(!chat.submit(ChatTarget(first)))
        assertTrue(chat.submit(ChatTarget(second)))
        testScheduler.runCurrent()
        assertTrue(sent.last("chat.send").string("messageId") != request.string("messageId"))
        assertEquals("First", sent.last("chat.send").string("text"))
        assertEquals(second, sent.last("chat.send").string("destination"))
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("", chat.draft.text.toString())
    }

    @Test
    fun sendSettlesAfterLeavingTheScreenAndIgnoresOldSavedState() = runTest {
        val sent = SentCommands()
        val store = testChatStore(sent.sink, backgroundScope)
        val chat = store.chat("session")
        chat.restore(null)
        val watching = backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { chat.watch() }
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        store.links.receive(event("document.opened", """"pipe":"$pipe""""))
        chat.receive(
            """{"snapshot":{"destination":"one","revision":1,"state":"idle","facts":{},"items":[]}}"""
                .encodeToByteArray()
        )
        chat.write("/review a shared note")
        assertTrue(chat.submit(ChatTarget("one")))
        assertTrue(sent.last("chat.send").flag("literal"))
        val saved = checkNotNull(chat.savedMessage())
        watching.cancel()
        testScheduler.runCurrent()
        store.releaseIdleHistory()
        assertEquals("one", chat.view.value.chat?.destination)
        assertTrue(chat.sending.value)
        assertTrue(!chat.submit(ChatTarget("one")))
        assertEquals(listOf("document.open", "chat.send"), sent.types)
        sent.reply("chat.send")
        testScheduler.runCurrent()
        chat.restore(saved)
        assertEquals("", chat.draft.text.toString())
        assertTrue(!chat.sending.value)
        assertNull(chat.savedMessage())
        assertEquals(listOf("document.open", "chat.send", "document.close"), sent.types)
    }

    @Test
    fun restoredAttachmentsCannotSilentlyBecomeATextOnlyRetry() = runTest {
        for (words in listOf("Look at this", "")) {
            val sent = SentCommands()
            val chat = openChat(sent)
            val saved = SessionChat.Attempt("original", words, listOf("photo.jpg", "report.pdf"))
            chat.restore(SessionChat.SavedMessage("session", "one", null, saved))
            chat.receive(
                """{"snapshot":{"destination":"one","revision":1,"state":"idle","facts":{},"items":[]}}"""
                    .encodeToByteArray()
            )
            assertEquals(words, chat.draft.text.toString())
            chat.keep("More", ChatTarget("one"))
            assertTrue(!chat.submit(ChatTarget("one")))
            assertEquals(listOf("document.open"), sent.types)
            assertEquals(listOf("photo.jpg", "report.pdf"), chat.missingFiles)
            chat.removeMissingFiles()
            assertNull(chat.savedMessage())
            assertTrue(chat.submit(ChatTarget("one")))
            assertTrue(sent.last("chat.send").string("messageId") != "original")
            sent.reply("chat.send")
            testScheduler.runCurrent()
        }
    }

    @Test
    fun aRestoredAttemptWaitsForItsConversationAndCannotReplaceAnotherStoredDraft() = runTest {
        val first = "ab".repeat(32)
        val second = "cd".repeat(32)
        fun SessionChat.show(destination: String, key: String?) {
            val facts = key?.let { """"draftKey":"$it"""" }.orEmpty()
            receive(
                """{"snapshot":{"destination":"$destination","revision":1,"state":"idle",
                    "facts":{$facts},"items":[]}}""".encodeToByteArray()
            )
            testScheduler.runCurrent()
        }
        val before = SentCommands()
        val original = openChat(before)
        original.show("one", first)
        before.reply("chat.draft")
        testScheduler.runCurrent()
        original.write("/private")
        assertTrue(original.submit(original.view.value.target))
        val id = before.last("chat.send").string("messageId")
        val state = RuntimeJson.encodeToString(checkNotNull(original.savedMessage()))
        val saved = RuntimeJson.decodeFromString<SessionChat.SavedMessage>(state)
        val files = listOf("private.pdf")
        for (old in listOf(saved, saved.copy(attempt = null, missingFiles = files))) {
            val sent = SentCommands()
            val chat = openChat(sent)
            chat.restore(old)
            assertTrue(chat.draft.text.isEmpty() && chat.missingFiles.isEmpty())
            chat.show("one", second)
            assertEquals(second, sent.last("chat.draft").string("key"))
            sent.reply("chat.draft", """"draft":{"text":"Keep this"}""")
            testScheduler.runCurrent()
            assertEquals("Keep this", chat.draft.text.toString())
            assertTrue(chat.missingFiles.isEmpty())
            assertNull(chat.savedMessage())
            assertEquals(listOf("document.open", "chat.draft"), sent.types)
        }

        val sent = SentCommands()
        val resumed = openChat(sent)
        resumed.restore(saved)
        resumed.show("reopened", null)
        assertTrue(resumed.draft.text.isEmpty())
        assertEquals(saved, resumed.savedMessage())
        resumed.receive(
            """{"update":{"revision":2,"changes":[{"change":"facts","facts":{"draftKey":"$first"}}]}}"""
                .encodeToByteArray()
        )
        testScheduler.runCurrent()
        sent.reply("chat.draft")
        testScheduler.runCurrent()
        assertEquals("/private", resumed.draft.text.toString())
        assertTrue(resumed.submit(resumed.view.value.target))
        assertEquals(id, sent.last("chat.send").string("messageId"))
        assertTrue(sent.last("chat.send").flag("literal"))
        resumed.show("another", second)
        sent.reply("chat.draft", """"draft":{"text":"A newer draft"}""")
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("A newer draft", resumed.draft.text.toString())
        assertEquals(first, sent.last("chat.saveDraft").string("key"))

        val later = SentCommands()
        val edited = openChat(later)
        edited.show("one", first)
        edited.restore(saved)
        later.reply("chat.draft", """"draft":{"text":"After saving the screen"}""")
        testScheduler.runCurrent()
        assertEquals("After saving the screen", edited.draft.text.toString())
        assertNull(edited.savedMessage())

        val delayed = SentCommands()
        val reset = openChat(delayed)
        reset.restore(saved.copy(draftKey = null))
        reset.show("one", null)
        assertEquals("/private", reset.draft.text.toString())
        reset.show("two", second)
        assertEquals(listOf("document.open", "chat.draft"), delayed.types)
        delayed.reply("chat.draft", """"draft":{"text":"Other conversation"}""")
        testScheduler.runCurrent()
        assertEquals("Other conversation", reset.draft.text.toString())
        assertNull(reset.savedMessage())
    }

    @Test
    fun lostSpokenReplyKeepsItsWordsAndRetryIdAndLateSuccessLeavesEditsAlone() = runTest {
        val sent = SentCommands()
        val chat = openChat(sent)
        chat.receive(
            """{"snapshot":{"destination":"one","revision":1,"state":"idle","facts":{},"items":[]}}"""
                .encodeToByteArray()
        )
        chat.draft.setTextAndPlaceCursorAtEnd("/review   ")
        chat.keep("spoken", ChatTarget("one"))
        assertTrue(chat.submit(ChatTarget("one")))
        val id = sent.last("chat.send").string("messageId")
        assertTrue(sent.last("chat.send").flag("literal"))
        sent.sink.abandonPending()
        testScheduler.runCurrent()
        assertTrue(chat.submit(ChatTarget("one")))
        assertEquals(id, sent.last("chat.send").string("messageId"))
        assertTrue(sent.last("chat.send").flag("literal"))
        assertEquals("/review   spoken", chat.draft.text.toString())
        chat.draft.setTextAndPlaceCursorAtEnd("new draft")
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("new draft", chat.draft.text.toString())
        assertTrue(chat.submit(ChatTarget("one")))
        chat.draft.edit { append("  indented") }
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("  indented", chat.draft.text.toString())
        assertTrue(chat.submit(ChatTarget("one")))
        chat.draft.edit { append(" and") }
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("and", chat.draft.text.toString())
    }

    @Test
    fun canvasWordsJoinTheSameDraftEvenWithNoChatScreen() = runTest {
        val store = testChatStore(SentCommands().sink, backgroundScope)
        val chat = store.chat("session")
        chat.draft.setTextAndPlaceCursorAtEnd("Review")
        chat.write("the selected passage")
        assertEquals("Review the selected passage", chat.draft.text.toString())
        assertTrue(chat.focusDraft)
        store.reset()
        chat.write("Late text")
        assertEquals("", chat.draft.text.toString())
        assertTrue(!chat.submit(ChatTarget("one")))
    }

    @Test
    fun controlsUseTheVisibleConversationAndTheLatestStreamedRevision() = runTest {
        val sent = SentCommands()
        val chat = openChat(sent)
        val destination = "01927cb7-97ae-727d-a720-751ee686bbc3"
        chat.receive(
            """{"snapshot":{"destination":"$destination","revision":7,"state":"working","facts":{},
                "items":[{"id":"a","at":1,"body":{"kind":"text","text":"Hi","live":true}}],
                "peers":[{"terminal":"other","name":"Review","agent":"codex"}],
                "settings":[{"key":"mode","kind":"choice","label":"Mode","value":"ask","options":["ask","auto"]}]}}"""
                .encodeToByteArray()
        )
        chat.receive(
            """{"update":{"revision":8,"changes":[{"change":"text","id":"a","text":"!"}]}}""".encodeToByteArray()
        )
        fun control(name: String) = sent.action().also { action ->
            assertEquals(name, action.string("do"))
            assertEquals(destination, action.string("destination"))
        }
        chat.stop()
        assertEquals("8", control("stop").string("revision"))
        val peer = chat.view.value.peers.single()
        assertTrue(!chat.handOff(peer.copy(terminal = "removed")))
        assertTrue(chat.handOff(peer))
        control("handOff")
        chat.askSettings()
        control("settings")
        val setting = chat.view.value.settings.single()
        chat.set(setting, "auto")
        control("set")
        chat.set(setting, "ask")
        assertEquals("auto", chat.view.value.settings.single().value)
    }

    @Test
    fun approvalsKeepTheDurationOfARuleSeparateFromItsSubject() {
        for (session in listOf(true, false)) {
            val permission = RuntimeJson.decodeFromString<AskBody>(
                """{"kind":"permission","tool":{"kind":"command","name":"shell","state":"asking"},
                    "always":{"kind":"rule","text":"python3","session":$session}}"""
            ) as AskBody.Permission
            assertEquals(AskAlways.Rule("python3", session), permission.always)
        }
    }

    @Test
    fun answersAdvanceTheCardAndComposerTogetherBeforeConfirmation() = runTest {
        val sent = SentCommands()
        val chat = openChat(sent)
        chat.write("/review later")
        chat.receive(
            """{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],"asks":[
                {"id":"first","body":{"kind":"plan","text":"Read","choices":["go"]}},
                {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
            ]}}""".encodeToByteArray()
        )
        val first = requireNotNull(chat.view.value.question)
        assertTrue(!chat.submit(chat.view.value.target))
        assertEquals(listOf("document.open"), sent.types)
        assertTrue(!chat.answer(chat.view.value.replies[1].ask, ChatAnswer.Plan(PlanChoice.GO)))
        assertTrue(chat.answer(first, ChatAnswer.Deny(null)))
        assertEquals("second", chat.view.value.question?.id)
        assertTrue(!chat.answer(first, ChatAnswer.Plan(PlanChoice.GO)))
        assertTrue(chat.field().text.isEmpty())
        chat.field().setTextAndPlaceCursorAtEnd("Only read")
        assertTrue(chat.submit(chat.view.value.target))
        val action = sent.action()
        assertEquals("second", action.string("ask"))
        assertEquals(ChatAnswer.Deny("Only read").json(), action["answer"])
        assertEquals("/review later", chat.draft.text.toString())
        assertTrue(chat.literalDraft)
        assertTrue(chat.view.value.canWriteMessage)
        assertEquals(null, chat.view.value.question)
        chat.receive(
            """{"update":{"revision":2,"changes":[{"change":"asks","asks":[{"id":"native","body":{"kind":"terminal"}}]}]}}"""
                .encodeToByteArray()
        )
        assertEquals(AskBody.Terminal, chat.view.value.question?.body)
        assertTrue(!chat.view.value.canCompose)
        chat.draft.setTextAndPlaceCursorAtEnd("Private")
        assertTrue(!chat.submit(chat.view.value.target))
    }

    @Test
    fun reconnectRecoversOnlyUnconfirmedRepliesInQuestionOrder() = runTest {
        val sent = SentCommands()
        val chat = openChat(sent)

        fun show(destination: String = "one", first: String = "Read") {
            chat.receive(
                """{"snapshot":{"destination":"$destination","revision":1,"state":"asking","facts":{},"items":[],"asks":[
                    {"id":"first","body":{"kind":"plan","text":"$first","choices":["go"]}},
                    {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
                ]}}""".encodeToByteArray()
            )
        }

        fun reply(text: String) {
            chat.field().setTextAndPlaceCursorAtEnd(text)
            assertTrue(chat.submit(chat.view.value.target))
        }
        show()
        reply("Wait")
        reply("Do not write")
        show()
        assertEquals("Wait", chat.field().text.toString())
        assertEquals(2, sent.types.count { it == "document.send" })
        assertTrue(chat.submit(chat.view.value.target))
        assertEquals("Do not write", chat.field().text.toString())
        assertTrue(chat.submit(chat.view.value.target))
        chat.draft.setTextAndPlaceCursorAtEnd("My newer draft")
        show()
        assertEquals("Wait", chat.field().text.toString())
        assertEquals("My newer draft", chat.draft.text.toString())
        chat.draft.setTextAndPlaceCursorAtEnd("")
        val oldPlan = requireNotNull(chat.view.value.question)
        reply("For the old plan")
        show(first = "Publish")
        assertTrue(!chat.answer(oldPlan, ChatAnswer.Plan(PlanChoice.GO)))
        assertTrue(chat.field().text.isEmpty())
        reply("For this conversation")
        show(destination = "two", first = "Publish")
        assertTrue(chat.field().text.isEmpty())
        assertEquals(6, sent.types.count { it == "document.send" })

        val closed = """{"update":{"revision":2,"changes":[{"change":"asks","asks":[]}]}}""".encodeToByteArray()
        for (edited in listOf(null, "For review", "My changes")) {
            show()
            reply("For review")
            show()
            assertEquals("For review", chat.field().text.toString())
            if (edited != null) {
                chat.field().setTextAndPlaceCursorAtEnd("Revision")
                chat.field().setTextAndPlaceCursorAtEnd(edited)
            }
            chat.receive(closed)
            assertEquals(if (edited == "My changes") edited else "", chat.draft.text.toString())
        }
        assertEquals(9, sent.types.count { it == "document.send" })

        show()
        reply("Check")
        reply("Keep")
        val rejected = """{"answerRejected":"first"}""".encodeToByteArray()
        chat.receive(rejected)
        assertEquals("Check", chat.field().text.toString())
        assertEquals("first", chat.view.value.question?.id)
        chat.field().setTextAndPlaceCursorAtEnd("Edit")
        chat.receive(rejected)
        assertEquals("Edit", chat.field().text.toString())
        assertEquals(11, sent.types.count { it == "document.send" })
        assertTrue(chat.submit(chat.view.value.target))
        assertNull(chat.view.value.question)
    }

    @Test
    fun wordsUnderAQuestionBecomeTheMessageWhenTheyWereNotSent() = runTest {
        val sent = SentCommands()
        val chat = openChat(sent)
        fun show(asking: Boolean) {
            val ask = if (asking) """{"id":"a","body":{"kind":"plan","text":"Review","choices":["go"]}}""" else ""
            chat.receive(
                """{"snapshot":{"destination":"one","revision":1,"state":"asking","facts":{},"items":[],"asks":[$ask]}}"""
                    .encodeToByteArray()
            )
        }
        show(true)
        chat.field().setTextAndPlaceCursorAtEnd("Use the staging database")
        assertTrue(chat.answer(requireNotNull(chat.view.value.question), ChatAnswer.Plan(PlanChoice.GO)))
        show(false)
        assertEquals("Use the staging database", chat.draft.text.toString())

        show(true)
        chat.field().setTextAndPlaceCursorAtEnd("Run the linter first")
        show(false)
        assertEquals("Use the staging database Run the linter first", chat.draft.text.toString())

        chat.draft.clearText()
        show(true)
        chat.field().setTextAndPlaceCursorAtEnd("Never sent")
        sent.result = Ffi.BUSY
        assertTrue(!chat.submit(chat.view.value.target))
        sent.result = Ffi.OK
        show(false)
        assertEquals("Never sent", chat.draft.text.toString())
    }

    @Test
    fun aDelayedMenuCannotWriteToANewConversationOrAnswerAQuestion() = runTest {
        val chat = testChatStore(SentCommands().sink, backgroundScope).chat("session")
        fun show(destination: String, asks: String = "[]") {
            chat.receive(
                """{"snapshot":{"destination":"$destination","revision":1,"state":"idle","facts":{},"items":[],"asks":$asks}}"""
                    .encodeToByteArray()
            )
        }
        show("one")
        var talking = false
        val menu = chat.messageActions("one") { talking }
        menu.reuse("First")
        assertEquals("First", chat.draft.text.toString())
        chat.draft.setTextAndPlaceCursorAtEnd("")
        talking = true
        menu.quote("During voice input")
        talking = false
        show("one", """[{"id":"question","body":{"kind":"plan","text":"Read","choices":["go"]}}]""")
        menu.reuse("Late")
        menu.quote("Later")
        assertTrue(chat.draft.text.isEmpty())
        show("two")
        menu.reuse("First")
        menu.quote("First")
        assertTrue(chat.draft.text.isEmpty())
        chat.messageActions("two") { false }.quote("Second")
        assertEquals("> Second\n\n", chat.draft.text.toString())
    }

    @Test
    fun reconnectKeepsTheLiveRowButAReplacementConversationCannotRewriteIt() = runTest {
        val chat = testChatStore(SentCommands().sink, backgroundScope).chat("session")
        fun show(destination: String, words: String) {
            chat.receive(
                """{"snapshot":{"destination":"$destination","revision":1,"state":"working","facts":{},"items":[
                    {"id":"a","at":1,"body":{"kind":"text","text":"$words","live":true}}
                ]}}""".encodeToByteArray()
            )
        }
        chat.draft.setTextAndPlaceCursorAtEnd("Keep my words")
        show("one", "Here")
        val old = checkNotNull(chat.writing("a"))
        show("one", "Here again")
        assertTrue(chat.writing("a") === old)
        show("two", "Elsewhere")
        assertEquals("Here again", old.text)
        assertEquals("Elsewhere", chat.writing("a")?.text)
        assertEquals("Keep my words", chat.draft.text.toString())
    }

    @Test
    fun helpersCanOutliveTheTurnAndLeaveWhenTheConversationChanges() = runTest {
        val chat = testChatStore(SentCommands().sink, backgroundScope).chat("session")
        chat.receive(
            """{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"idle","facts":{},"items":[],
                "helpers":[{"id":"child:a","name":"check","task":"small","steps":0,"said":""}]}}""".encodeToByteArray()
        )
        assertEquals(listOf("check"), chat.view.value.helpers.map { it.name })
        chat.receive(
            """{"update":{"revision":2,"changes":[{"change":"helpers","helpers":[
                {"id":"child:b","name":"review","task":"large","steps":1,"said":"Ready"}
            ]}]}}""".encodeToByteArray()
        )
        assertEquals(listOf("Ready"), chat.view.value.helpers.map { it.said })
        chat.receive(
            """{"update":{"revision":3,"changes":[
                {"change":"reset","destination":"01927cb7-97ae-727d-a720-751ee686bbc4"}
            ]}}""".encodeToByteArray()
        )
        assertTrue(chat.view.value.helpers.isEmpty())
    }

    @Test
    fun commandPreviewAndPlanGrowIndependentlyWithoutSplittingEmoji() {
        val snapshot = RuntimeJson.decodeFromString<ChatFrame>(
            """{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
                {"id":"c","at":1,"body":{"kind":"tool","tool":{"name":"shell","kind":"command","state":"running",
                 "detail":{"kind":"command","command":"list","output":"🙂a middle","background":true}}}},
                {"id":"p","at":2,"body":{"kind":"tool","tool":{"name":"plan","kind":"plan","state":"running","detail":{"kind":"plan","text":"α"}}}}
            ]}}"""
        ).snapshot!!
        val update = RuntimeJson.decodeFromString<ChatFrame>(
            """{"update":{"revision":2,"changes":[
                {"change":"toolText","id":"c","text":"🧑β","clip":{"head":3,"tail":3,"separator":"\n…\n"}},
                {"change":"toolText","id":"p","text":"β"}
            ]}}"""
        ).update!!
        val tools = requireNotNull(snapshot.applying(update)).items.map { (it.body as ChatBody.Tool).tool.detail }
        assertEquals(ChatToolDetail.Command("list", "🙂a\n…\n🧑β", background = true), tools[0])
        assertEquals(ChatToolDetail.Plan("αβ"), tools[1])
    }

    @Test
    fun earlierMessagesDoNotRestartTheStreamingReply() = runTest {
        val chat = testChatStore(SentCommands().sink, backgroundScope).chat("session")
        chat.receive(
            """{"snapshot":{"destination":"one","revision":1,"state":"working","facts":{},"items":[
                {"id":"b","at":2,"body":{"kind":"text","text":"Here","live":true}}
            ]}}""".encodeToByteArray()
        )
        val writing = checkNotNull(chat.writing("b"))
        chat.receive(
            """{"update":{"revision":2,"changes":[
                {"change":"insert","index":0,"items":[{"id":"a","at":1,"body":{"kind":"text","text":"Checking."}}]},
                {"change":"text","id":"b","text":" again"}
            ]}}""".encodeToByteArray()
        )
        assertEquals(listOf("a", "b"), chat.view.value.chat?.items?.map { it.id })
        assertTrue(chat.writing("b") === writing)
        assertEquals("Here again", writing.text)
        chat.receive(
            """{"update":{"revision":3,"changes":[
                {"change":"insert","index":4,"items":[]},
                {"change":"text","id":"b","text":" wrong"}
            ]}}""".encodeToByteArray()
        )
        assertTrue(!chat.view.value.linked)
        assertEquals("Here again", writing.text)
    }

    @Test
    fun streamedRepliesMatchReconnectSnapshot() = runTest {
        val chat = testChatStore(SentCommands().sink, backgroundScope).chat("session")
        val replay = checkNotNull(javaClass.getResourceAsStream("/replies.jsonl"))
        val frames = replay.bufferedReader().use { it.readLines() }.iterator()
        fun next() = chat.receive(frames.next().encodeToByteArray())
        next()
        assertNull(chat.view.value.now)
        next()
        assertEquals(ChatNow.Retrying, chat.view.value.now)
        val writing = checkNotNull(chat.writing("middle")).text
        next()
        assertNull(chat.view.value.now)
        val settled = checkNotNull(chat.view.value.chat)
        assertEquals(ChatBody.Text(writing), settled.items.single { it.id == "middle" }.body)
        next()
        assertEquals(settled, chat.view.value.chat)
        next()
        val rows = checkNotNull(chat.view.value.chat).rows
        assertEquals(TurnEnd.STOPPED, rows.last().end?.how)
        assertTrue(rows.any { it.work?.failed == 1 })
    }

    @Test
    fun interleavedDeltasKeepReasoningSeparateFromAnswers() {
        val snapshot = RuntimeJson.decodeFromString<ChatFrame>(
            """{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
                {"id":"r","at":1,"body":{"kind":"reasoning","text":"One","live":true}},
                {"id":"f","at":2,"body":{"kind":"canvasFile","key":"/shown/report.md","name":"report.md"}},
                {"id":"a","at":3,"body":{"kind":"text","text":"An","live":true}},
                {"id":"s","at":4,"body":{"kind":"sources","sources":[{"label":"Docs","url":"https://example.org/"}]}}
            ]}}"""
        ).snapshot!!
        val update = RuntimeJson.decodeFromString<ChatFrame>(
            """{"update":{"revision":2,"changes":[
                {"change":"text","id":"r","text":" thought"},{"change":"text","id":"a","text":" answer"},
                {"change":"state","state":"idle"}
            ]}}"""
        ).update!!
        val bodies = requireNotNull(snapshot.applying(update)).items.associate { it.id to it.body }
        assertEquals("One thought", (bodies["r"] as ChatBody.Reasoning).text)
        assertEquals("An answer", (bodies["a"] as ChatBody.Text).text)
        assertEquals("/shown/report.md", (bodies["f"] as ChatBody.CanvasFile).key)
        assertEquals("https://example.org/", (bodies["s"] as ChatBody.Sources).sources.single().url)
    }
}
