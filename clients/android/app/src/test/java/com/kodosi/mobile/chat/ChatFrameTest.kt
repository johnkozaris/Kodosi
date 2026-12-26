package com.kodosi.mobile.chat

import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import com.kodosi.mobile.BuildConfig.KODOSI_FFI_BUSY
import com.kodosi.mobile.BuildConfig.KODOSI_FFI_OK
import com.kodosi.mobile.chat.draft.ChatDraft
import com.kodosi.mobile.chat.draft.messageActions
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.answer
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.pieces
import com.kodosi.mobile.runtime.refusal
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.testChatStore
import com.kodosi.mobile.talk.HeardWords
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
        val pipe = sent.last("pipe.open").string("pipe")
        sent.reply("pipe.open")
        store.links.receive(event("pipe.opened", """"pipe":"$pipe""""))
        return chat
    }

    private fun SentCommands.action(): JsonObject =
        RuntimeJson.parseToJsonElement(last("frame").string("data")).jsonObject

    /** Shows a conversation the way the runtime does: its unsent message comes first. */
    private fun SessionChat.show(destination: String, key: String?, draft: String? = null, asking: Boolean = false) {
        if (draft != null) receive("""{"draft":{"key":"$key","draft":{$draft}}}""".encodeToByteArray())
        val named = key?.let { """"$it"""" }
        val ask = if (asking) """{"id":"a","body":{"kind":"plan","text":"Review","choices":["go"]}}""" else ""
        receive(
            """{"snapshot":{"destination":"$destination","revision":1,"state":"idle",
                "facts":{"draftKey":$named},"items":[],"asks":[$ask]}}""".encodeToByteArray()
        )
    }

    private fun JsonObject.conversation(): String = (this["place"] as JsonObject).string("conversation")

    private fun JsonObject.draft(): JsonObject = this["draft"] as JsonObject

    @Test
    fun wordsFromBeforeTheChatWasOpenNeverReplaceItsUnsentMessage() = runTest {
        val sent = SentCommands()
        val chat = testChatStore(sent.sink, backgroundScope).chat("session")
        val first = "ab".repeat(32)
        val second = "cd".repeat(32)
        fun saved() = sent.last("draft.save").let { it.conversation() to it.draft().string("text") }
        chat.write("from Notes")
        assertTrue(sent.types.isEmpty())
        chat.show("one", first, """"text":"/plan\n  later","literal":true""")
        assertEquals(pieces("/plan\n  later", "from Notes"), chat.draft.words.text.toString())
        assertTrue(chat.draft.literal)
        assertEquals(first to pieces("/plan\n  later", "from Notes"), saved())

        // An answer that nobody waits for any more joins the message too, also when the provider rebuilds the chat.
        chat.show("one", first, asking = true)
        chat.turnToQuestion()
        chat.field().setTextAndPlaceCursorAtEnd("Unfinished answer")
        chat.show("rebuilt", first)
        val joined = pieces("/plan\n  later", "from Notes", "Unfinished answer")
        assertEquals(joined, chat.draft.words.text.toString())

        // A new conversation without a key starts empty and keeps what is written until its key comes.
        chat.show("new", null)
        assertEquals(first to joined, saved())
        assertTrue(chat.draft.words.text.isEmpty())
        chat.draft.words.setTextAndPlaceCursorAtEnd("/compact")
        chat.show("new", second, """"text":""""")
        assertEquals("/compact", chat.draft.words.text.toString())
        assertTrue(!chat.draft.literal)
        assertEquals(second to "/compact", saved())

        val before = sent.types
        chat.show("one", first, """"text":"Stored"""")
        assertEquals("Stored", chat.draft.words.text.toString())
        assertEquals(before, sent.types)
    }

    @Test
    fun lateSpeechFollowsTheOriginalDraftAndNeverSendsToAReplacementConversation() = runTest {
        val sent = SentCommands()
        val chat = openChat(sent)
        val first = "ab".repeat(32)
        val second = "cd".repeat(32)
        chat.show("one", first, """"text":"Write"""")
        val target = checkNotNull(chat.view.value.target)
        chat.show("reconnected", first)
        assertTrue(!chat.submit(target))
        chat.keep("more", target)
        assertEquals(pieces("Write", "more"), chat.draft.words.text.toString())

        val resumed = checkNotNull(chat.view.value.target)
        chat.show("two", second)
        chat.draft.words.setTextAndPlaceCursorAtEnd("Different conversation")
        chat.keep("Last words", resumed)
        val append = sent.last("draft.append")
        assertEquals(first, append.conversation())
        assertEquals("Last words", append.string("text"))
        assertEquals("Different conversation", chat.draft.words.text.toString())
        chat.close()
        chat.keep("After sign-out", resumed)
        assertEquals(1, sent.types.count { it == "draft.append" })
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
                        {"question":"$title","options":[]},{
                            "question":"Route","optional":true,"options":[{"label":"Rail"}]
                        }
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
        val city = listOf(ChatPick.Words("Zürich 🚃"))
        assertEquals(ChatAnswer.Answers(listOf(city, emptyList())), draft.answers())
        draft.pick(1, 0)
        chat.write("Keep this draft")
        store.releaseIdleHistory()
        assertTrue(chat.view.value.items.isEmpty())
        assertNull(chat.writing("a"))
        assertEquals("Keep this draft", chat.draft.words.text.toString())
        val restored = show()
        assertTrue(restored.complete)
        assertEquals("""{"kind":"answers","answers":[["Zürich 🚃"],[0]]}""", restored.answers().json().toString())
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
        assertEquals("keep original", chat.draft.words.text.toString())
        assertEquals("second", chat.view.value.question?.id)
        chat.receive(
            """{"snapshot":{"destination":"two","revision":1,"state":"idle","facts":{},"items":[]}}"""
                .encodeToByteArray()
        )
        chat.draft.words.setTextAndPlaceCursorAtEnd("new conversation")
        chat.keep("late speech", target)
        assertEquals("new conversation", chat.draft.words.text.toString())
        assertEquals(listOf("pipe.open"), sent.types)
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
        chat.draft.words.setTextAndPlaceCursorAtEnd("First")
        assertTrue(chat.submit(ChatTarget(first)))
        chat.receive(
            """{"update":{"revision":2,"changes":[{"change":"reset","destination":"$second"}]}}""".encodeToByteArray()
        )
        testScheduler.runCurrent()
        val request = sent.last("chat.send")
        assertEquals(first, request.string("destination"))
        val requestId = request.string("requestId")
        sent.sink.receive(
            refusal(requestId, "chat.send", "Conversation changed", "notSent")
        )
        testScheduler.runCurrent()
        assertEquals("First", chat.draft.words.text.toString())
        assertEquals("Conversation changed", chat.draft.failure)
        assertTrue(!chat.submit(ChatTarget(first)))
        assertTrue(chat.submit(ChatTarget(second)))
        testScheduler.runCurrent()
        assertEquals("First", sent.last("chat.send").draft().string("text"))
        assertEquals(second, sent.last("chat.send").string("destination"))
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("", chat.draft.words.text.toString())
    }

    @Test
    fun sendSettlesAfterLeavingTheScreen() = runTest {
        val sent = SentCommands()
        val store = testChatStore(sent.sink, backgroundScope)
        val chat = store.chat("session")
        chat.restore(null)
        val watching = backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { chat.watch() }
        val pipe = sent.last("pipe.open").string("pipe")
        sent.reply("pipe.open")
        store.links.receive(event("pipe.opened", """"pipe":"$pipe""""))
        chat.receive(
            """{"snapshot":{"destination":"one","revision":1,"state":"idle","facts":{},"items":[]}}"""
                .encodeToByteArray()
        )
        chat.write("/review a shared note")
        assertTrue(chat.submit(ChatTarget("one")))
        assertTrue(sent.last("chat.send").draft().flag("literal"))
        watching.cancel()
        testScheduler.runCurrent()
        store.releaseIdleHistory()
        assertEquals("one", chat.view.value.chat?.destination)
        assertTrue(chat.draft.sending)
        assertTrue(!chat.submit(ChatTarget("one")))
        assertEquals(listOf("pipe.open", "chat.send"), sent.types)
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("", chat.draft.words.text.toString())
        assertTrue(!chat.draft.sending)
        assertEquals(listOf("pipe.open", "chat.send", "pipe.close"), sent.types)
    }

    @Test
    fun aMessageDoesNotGoOutWithoutTheFilesThatEndedWithTheApp() = runTest {
        val first = "ab".repeat(32)
        val files = listOf("photo.jpg", "report.pdf")
        val saved = ChatDraft.Saved("session", "one", first, files)
        val sent = SentCommands()
        val chat = openChat(sent)
        chat.restore(saved)
        chat.show("reopened", null)
        assertEquals("its conversation has no name yet", saved, chat.savedMessage())
        assertTrue(chat.draft.missingFiles.isEmpty())
        chat.show("reopened", first, """"text":"Look at this"""")
        assertEquals(files, chat.draft.missingFiles)
        assertTrue(!chat.submit(chat.view.value.target))
        assertTrue("chat.send" !in sent.types)
        chat.draft.removeMissingFiles()
        assertNull(chat.savedMessage())
        assertTrue(chat.submit(chat.view.value.target))
        assertEquals(first, sent.last("chat.send").string("conversation"))

        val other = openChat(SentCommands())
        other.restore(saved)
        other.show("one", "cd".repeat(32), """"text":"Keep this"""")
        assertTrue(other.draft.missingFiles.isEmpty())
        assertNull(other.savedMessage())
    }

    @Test
    fun wordsStayAfterALostAnswerAndALateOneLeavesEditsAlone() = runTest {
        val sent = SentCommands()
        val chat = openChat(sent)
        chat.show("one", null)
        chat.write("/review spoken")
        assertTrue(chat.submit(ChatTarget("one")))
        sent.lose("chat.send")
        testScheduler.runCurrent()
        assertEquals("/review spoken", chat.draft.words.text.toString())
        assertTrue(chat.submit(ChatTarget("one")))
        assertTrue(sent.last("chat.send").draft().flag("literal"))
        chat.draft.words.setTextAndPlaceCursorAtEnd("new draft")
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("new draft", chat.draft.words.text.toString())
        assertTrue(chat.submit(ChatTarget("one")))
        chat.draft.words.edit { append(" and") }
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("and", chat.draft.words.text.toString().trim())
    }

    @Test
    fun canvasWordsJoinTheSameDraftEvenWithNoChatScreen() = runTest {
        val store = testChatStore(SentCommands().sink, backgroundScope)
        val chat = store.chat("session")
        chat.draft.words.setTextAndPlaceCursorAtEnd("Review")
        chat.write("the selected passage")
        assertEquals(pieces("Review", "the selected passage"), chat.draft.words.text.toString())
        assertTrue(chat.focusDraft)
        store.reset()
        chat.write("Late text")
        assertEquals("", chat.draft.words.text.toString())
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
        chat.turnToQuestion()
        assertTrue(!chat.submit(chat.view.value.target))
        assertEquals(listOf("pipe.open"), sent.types)
        assertTrue(!chat.answer(chat.view.value.replies[1].ask, ChatAnswer.Plan(PlanChoice.GO)))
        assertTrue(chat.answer(first, ChatAnswer.Deny(null)))
        assertEquals("second", chat.view.value.question?.id)
        assertTrue(!chat.answer(first, ChatAnswer.Plan(PlanChoice.GO)))
        chat.turnToQuestion()
        assertTrue(chat.field().text.isEmpty())
        chat.field().setTextAndPlaceCursorAtEnd("Only read")
        assertTrue(chat.submit(chat.view.value.target))
        val action = sent.action()
        assertEquals("second", action.string("ask"))
        assertEquals(ChatAnswer.Deny("Only read").json(), action["answer"])
        assertEquals("/review later", chat.draft.words.text.toString())
        assertTrue(chat.draft.literal)
        assertTrue(chat.view.value.canWriteMessage)
        assertEquals(null, chat.view.value.question)
        chat.receive(
            """{"update":{"revision":2,"changes":[{"change":"asks","asks":[{"id":"native","body":{"kind":"terminal"}}]}]}}"""
                .encodeToByteArray()
        )
        assertEquals(AskBody.Terminal, chat.view.value.question?.body)
        chat.draft.words.clearText()
        assertTrue(!chat.view.value.canCompose)
        assertTrue(!chat.submit(chat.view.value.target))
    }

    @Test
    fun aQuestionLeavesTheBoxToTheMessageThatThePersonWrites() = runTest {
        val sent = SentCommands()
        val chat = openChat(sent)
        fun asked() = chat.view.value.target?.question?.id
        chat.show("one", null)
        chat.write("Also add the")
        chat.show("one", null, asking = true)
        assertNull(asked())
        chat.field().edit { append(" dark colours") }
        assertTrue(chat.submit(chat.view.value.target))
        assertEquals("Also add the dark colours", sent.last("chat.send").draft().string("text"))
        assertTrue("frame" !in sent.types)
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("a", asked())

        chat.write("Later")
        assertNull(asked())
        chat.turnToQuestion()
        assertEquals("a", asked())
        chat.field().setTextAndPlaceCursorAtEnd("Only read")
        assertTrue(chat.submit(chat.view.value.target))
        assertEquals(ChatAnswer.Deny("Only read").json(), sent.action()["answer"])
        assertEquals("Later", chat.field().text.toString())

        chat.show("one", null)
        chat.draft.words.clearText()
        chat.draft.writing = true
        chat.show("one", null, asking = true)
        assertNull(asked())
        chat.draft.writing = false
        assertEquals("a", asked())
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
        assertEquals(2, sent.types.count { it == "frame" })
        assertTrue(chat.submit(chat.view.value.target))
        assertEquals("Do not write", chat.field().text.toString())
        assertTrue(chat.submit(chat.view.value.target))
        chat.draft.words.setTextAndPlaceCursorAtEnd("My newer draft")
        show()
        assertEquals("Wait", chat.field().text.toString())
        assertEquals("My newer draft", chat.draft.words.text.toString())
        chat.draft.words.setTextAndPlaceCursorAtEnd("")
        val oldPlan = requireNotNull(chat.view.value.question)
        reply("For the old plan")
        show(first = "Publish")
        assertTrue(!chat.answer(oldPlan, ChatAnswer.Plan(PlanChoice.GO)))
        assertTrue(chat.field().text.isEmpty())
        reply("For this conversation")
        show(destination = "two", first = "Publish")
        assertTrue(chat.field().text.isEmpty())
        assertEquals(6, sent.types.count { it == "frame" })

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
            assertEquals(if (edited == "My changes") edited else "", chat.draft.words.text.toString())
        }
        assertEquals(9, sent.types.count { it == "frame" })

        chat.draft.words.clearText()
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
        assertEquals(11, sent.types.count { it == "frame" })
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
        assertEquals("Use the staging database", chat.draft.words.text.toString())

        show(true)
        chat.turnToQuestion()
        chat.field().setTextAndPlaceCursorAtEnd("Run the linter first")
        show(false)
        val both = pieces("Use the staging database", "Run the linter first")
        assertEquals(both, chat.draft.words.text.toString())

        chat.draft.words.clearText()
        show(true)
        chat.field().setTextAndPlaceCursorAtEnd("Never sent")
        sent.result = KODOSI_FFI_BUSY
        assertTrue(!chat.submit(chat.view.value.target))
        sent.result = KODOSI_FFI_OK
        show(false)
        assertEquals("Never sent", chat.draft.words.text.toString())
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
        assertEquals("First", chat.draft.words.text.toString())
        chat.draft.words.setTextAndPlaceCursorAtEnd("")
        talking = true
        menu.quote("During voice input")
        talking = false
        show("one", """[{"id":"question","body":{"kind":"plan","text":"Read","choices":["go"]}}]""")
        menu.reuse("Late")
        menu.quote("Later")
        assertTrue(chat.draft.words.text.isEmpty())
        show("two")
        menu.reuse("First")
        menu.quote("First")
        assertTrue(chat.draft.words.text.isEmpty())
        chat.messageActions("two") { false }.quote("Second")
        assertEquals("> Second\n\n", chat.draft.words.text.toString())
    }

    @Test
    fun commandPreviewAndPlanGrowIndependentlyWithoutSplittingEmoji() {
        val snapshot = RuntimeJson.decodeFromString<ChatFrame>(
            """{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
                {"id":"c","at":1,"body":{"kind":"tool","tool":{"name":"shell","kind":"command","state":"running",
                 "detail":{"kind":"command","command":"list","output":"🙂a middle","background":true}}}},
                {"id":"p","at":2,"body":{"kind":"tool","tool":{"name":"plan","kind":"plan","state":"running",
                 "detail":{"kind":"plan","text":"α"}}}}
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
        val stopped = checkNotNull(chat.view.value.chat)
        assertEquals(TurnEnd.STOPPED, stopped.rows.last().end?.how)
        assertTrue(stopped.rows.any { it.work?.failed == 1 })
        val question = stopped.items.first().body as ChatBody.Person
        assertEquals(FromNote("Whales", "They sing at night."), question.fromNote)
    }
}
