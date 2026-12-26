package com.kodosi.mobile.dosi

import android.app.Application
import android.os.Looper
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.account.AccountState
import com.kodosi.mobile.account.ComputerPower
import com.kodosi.mobile.account.Device
import com.kodosi.mobile.account.SignIn
import com.kodosi.mobile.chat.draft.UnsentWords
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.answer
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.testDraftRule
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class)
class DosiLifecycleTest {
    @Test
    fun confirmingAWithdrawalRemovesTheFirstMessageButKeepsTheFollowingOne() = runTest {
        val dosi = DosiStore(SentCommands().sink, backgroundScope)
        val first = """{"id":"a","turn":"first","body":{"kind":"person","text":"Stop"}}"""
        val second = """{"id":"b","turn":"second","body":{"kind":"person","text":"Keep"}}"""
        val pending = """{"item":"a","computer":{"device":"mac","name":"Mac"},"cancellation":"Pending"}"""
        fun show(items: String, asks: String) {
            val snapshot = """{"shared":true,"items":[$items],"asks":[$asks],"earlier":false}"""
            dosi.receive(event("dosi.snapshot", """"dosi":$snapshot"""))
        }
        show("$first,$second", pending)
        assertEquals("Pending", dosi.state.value.snapshot?.asks?.first()?.cancellation)
        show(second, "")
        assertEquals(listOf("b"), dosi.state.value.items.map { it.id })
    }

    @Test
    fun aShortcutSurvivesColdStartupAndWaitingForKeysButCannotCrossAnAccount() {
        val app = AppModel(RuntimeEnvironment.getApplication())
        app.canvas.viewStep = { _, _ -> null }
        val sent = SentCommands()
        app.commands.transport = sent.sink.transport
        fun deliver(type: String, fields: String) {
            app.receive(event("""{"type":"$type","accountUserId":"owner","accountEpoch":1,$fields}"""))
        }

        app.wantTalk()
        app.receive(event("system.ready", ""))
        deliver("account.state", """"step":"ready","done":3,"deviceId":"phone"""")
        deliver(
            "devices.list",
            """"devices":[{"deviceId":"mac","label":"Studio"}]"""
        )
        deliver("power.state", """"computers":[{"deviceId":"mac","label":"Studio","online":true,"canStart":true}]""")
        val problem = "Can't load this chat. Trying again…"
        deliver("dosi.snapshot", """"dosi":{"shared":true,"syncProblem":"$problem"}""")
        assertTrue(app.dosiTalk.wanted)
        assertEquals(problem, app.dosi.state.value.snapshot?.syncProblem)
        app.dosi.draft.words.edit { append("hi") }
        app.dosi.submit(app.account.state.value)
        assertEquals("hi", app.dosi.draft.words.text.toString())
        assertFalse("dosi.send" in sent.types)
        assertNull(app.dosi.state.value.talkComputer(app.account.state.value))

        deliver(
            "dosi.status",
            """"dosi":{"state":"idle","takesMessages":true,"computer":{"device":"mac","name":"Studio"}}"""
        )
        deliver("dosi.snapshot", """"dosi":{"shared":true}""")
        assertNull(app.dosi.state.value.snapshot?.syncProblem)
        assertEquals("mac", app.dosi.state.value.talkComputer(app.account.state.value)?.device)
        repeat(2) { app.dosi.submit(app.account.state.value) }
        assertEquals(1, sent.types.count { it == "dosi.send" })
        assertEquals("owner", sent.last("dosi.send").string("accountUserId"))
        assertEquals("mac", sent.last("dosi.send").string("device"))

        app.receive(
            event(
                """{"type":"account.state","accountUserId":"next","accountEpoch":2,"step":"ready","done":3,"deviceId":"phone"}"""
            )
        )
        assertFalse(app.dosiTalk.wanted)
        assertNull(app.dosi.state.value.snapshot)
        assertTrue(app.dosi.draft.words.text.isEmpty())
        app.wantTalk()
        app.receive(
            event("""{"type":"account.state","accountUserId":null,"accountEpoch":3,"step":"signedOut","done":0}""")
        )
        assertFalse(app.dosiTalk.wanted)
    }

    @Test
    fun wordsForDosiAreKeptAlsoWhenThePageWasClosedAndOpenedAgain() {
        val app = AppModel(RuntimeEnvironment.getApplication())
        app.canvas.viewStep = { _, _ -> null }
        UnsentWords.rule = ::testDraftRule
        val sent = SentCommands()
        app.commands.transport = sent.sink.transport
        app.receive(event("system.ready", ""))
        app.receive(event("dosi.snapshot", """"dosi":{"shared":true}"""))
        val read = sent.last("draft.read").string("requestId")
        app.receive(answer(read, "draft.read", """"draft":{"text":"Kept"}"""))
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("Kept", app.dosi.draft.words.text.toString())

        app.forgetFiles()
        app.dosi.draft.words.setTextAndPlaceCursorAtEnd("Kept and more")
        app.dosi.draft.unsent.now()
        val saved = sent.last("draft.save")
        assertEquals("dosi", (saved["place"] as JsonObject).string("in"))
        assertEquals("Kept and more", (saved["draft"] as JsonObject).string("text"))
    }

    @Test
    fun aCallNeedsALiveComputerToStartAndTrustToContinue() {
        val mac = DosiComputer("mac", "Studio")
        val account = AccountState(
            userId = "owner",
            signIn = SignIn(SignIn.Step.READY, deviceId = "phone"),
            power = listOf("mac" to "Studio", "other" to "Office").associate { (id, name) ->
                id to ComputerPower(id, name, online = true, canStart = true)
            },
            devices = listOf(
                Device("mac", "Studio"),
                Device("other", "Office"),
                Device("phone", "Phone"),
                Device("recovery", "Key", recoveryKey = true)
            )
        )
        val state = DosiState(DosiStatus(DosiStatus.State.IDLE, takesMessages = true, computer = mac))
        assertEquals(mac, state.talkComputer(account))
        for (offline in listOf(account.copy(online = false), account.copy(power = account.power - "mac"))) {
            assertNull(state.talkComputer(offline))
            assertTrue(state.mayContinueTalk(offline, mac))
        }
        for (lost in listOf(
            account.copy(devices = account.devices.drop(1)),
            account.copy(signIn = SignIn(SignIn.Step.CHOOSING, deviceId = "phone")),
            account.copy(signIn = SignIn(SignIn.Step.READY, deviceId = "mac")),
            account.copy(devices = listOf(Device("mac", "Key", recoveryKey = true)))
        )) {
            assertFalse(state.mayContinueTalk(lost, mac))
        }
        val disconnected = state.copy(
            status = state.status.copy(state = DosiStatus.State.CONNECTING, takesMessages = false)
        )
        assertNull(disconnected.talkComputer(account))
        assertFalse(disconnected.mayContinueTalk(account, mac))
    }
}
