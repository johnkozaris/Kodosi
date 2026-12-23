package com.kodosi.mobile.account

import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.string
import kotlinx.coroutines.test.TestScope
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AccountStoreTest {
    private val sent = SentCommands()
    private val store = AccountStore(sent.sink, TestScope()) { "el" }

    private fun step(step: String, page: String = "") = store.receiveAccount(
        event(
            "account.state",
            """"step":"$step","done":0,"deviceId":"phone"${if (page.isEmpty()) "" else ""","page":"$page""""}"""
        )
    )

    @Test
    fun sleepAndTestNeedTheCurrentWarningAndAnOnlineComputer() {
        step("ready")
        store.receiveDevices(event("devices.list", """"devices":[{"deviceId":"desk","label":"Desk"}]"""))
        store.receiveDevices(event("devices.hosts", """"deviceIds":["desk"]"""))
        assertNull(store.state.value.readyForSleep("desk"))
        store.receivePower(event("power.state", """"computers":[{"deviceId":"desk","canTest":true}]"""))
        val ready = checkNotNull(store.state.value.readyForSleep("desk"))
        store.receiveConnection(event("connection.state", """"online":false"""))
        assertNull(store.state.value.readyForSleep("desk"))
        store.testWake(ready)
        store.receiveConnection(event("connection.state", """"online":true"""))
        store.receivePower(
            event("power.state", """"computers":[{"deviceId":"desk","canTest":true,"sleepWarning":"No helper"}]""")
        )
        store.testWake(ready)
        assertFalse("power.test" in sent.types)
        store.testWake(checkNotNull(store.state.value.readyForSleep("desk")))
        assertEquals("desk", sent.last("power.test").string("deviceId"))
        store.receiveDevices(event("devices.hosts", """"deviceIds":[]"""))
        assertNull(store.state.value.readyForSleep("desk"))
    }

    @Test
    fun opensOnlyPagesThatAreSafeToOpenAndEachOfThemOnce() {
        step("browser", "http://192.168.1.4/login")
        assertNull(store.state.value.signIn.address)
        step("browser", "https://id.kodosi.com/login")
        val page = checkNotNull(store.state.value.signIn.address)
        assertEquals("https://id.kodosi.com/login", page)
        assertTrue(store.opens(page))
        assertFalse(store.opens(page))
    }

    @Test
    fun passesTheBrowsersAnswerOnOnlyWhileItWaits() {
        store.finishSignIn("com.kodosi:/auth?code=1")
        assertFalse("auth.login.finish" in sent.types)
        step("browser", "https://id.kodosi.com/login")
        store.finishSignIn("com.kodosi:/auth?code=1")
        assertEquals("com.kodosi:/auth?code=1", sent.last("auth.login.finish").string("url"))
        step("finishing")
        store.finishSignIn("com.kodosi:/auth?code=1")
        assertEquals(1, sent.types.count { it == "auth.login.finish" })
    }
}
