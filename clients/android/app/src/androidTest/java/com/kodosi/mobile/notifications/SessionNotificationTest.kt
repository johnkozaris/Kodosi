package com.kodosi.mobile.notifications

import android.app.Notification
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.kodosi.mobile.AppPreferences
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionNotifications
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SessionNotificationTest {
    @Test
    fun aColdReceiverKeepsWaitingNotificationsPrivateAndRespectsHiddenSessions() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val preferences = AppPreferences(context)
        val previous = preferences.state.value
        val session = RuntimeSession(
            id = "019363fc-6fca-7000-8000-000000000001",
            incarnationId = "019363fc-6fca-7000-8000-000000000002",
            name = "Release validation",
            kind = RuntimeSession.Kind.REMOTE,
            status = RuntimeSession.Status.RUNNING,
            connectionState = RuntimeSession.Connection.CONNECTED,
            isWorking = false,
            isOwner = true,
            hostName = "Disposable computer"
        )
        val receiver = SessionNotifications(context, preferences)
        try {
            preferences.update { it.copy(notifications = true, lock = true) }
            receiver.account("native-notification-fixture")
            receiver.observe(listOf(session), "native-notification-fixture")
            val cold = SessionNotifications(context, preferences)
            val entry = PushedSession.list("${session.id}:claude:blocked:permission:1").single()
            val notification = checkNotNull(cold.notification(entry))
            assertEquals(session.name, notification.extras.getString(Notification.EXTRA_TITLE))
            assertTrue(notification.extras.getString(Notification.EXTRA_TEXT)!!.contains(session.hostName!!))
            assertEquals(Notification.VISIBILITY_SECRET, notification.visibility)
            assertTrue(notification.contentIntent.isImmutable)
            assertEquals(context.packageName, notification.contentIntent.creatorPackage)
            cold.observe(listOf(session.copy(hidden = true)), "native-notification-fixture")
            assertNull(cold.notification(entry))
            cold.account(null)
            assertNull(cold.notification(entry))
        } finally {
            receiver.reset()
            preferences.update { previous }
        }
    }
}
