package com.kodosi.mobile.notifications

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.util.Log
import com.google.firebase.FirebaseApp
import com.google.firebase.FirebaseOptions
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import com.kodosi.mobile.BuildConfig
import com.kodosi.mobile.KodosiApplication
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.tasks.await
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

// Android lint expects the deprecated onNewToken and does not know onRegistered, which replaces it.
@SuppressLint("MissingFirebaseInstanceTokenRefresh")
class MessagingService : FirebaseMessagingService() {
    override fun onMessageReceived(message: RemoteMessage) {
        val pushed = message.data["pushed"] ?: return
        (application as KodosiApplication).notifications.receive(PushedSession.list(pushed))
    }

    override fun onRegistered(installationId: String) {
        if (installationId.isBlank()) return
        if (waiting.getAndSet(null)?.complete(installationId) == true) return
        synchronize(force = true, installationId)
    }

    override fun onDeletedMessages() {
        synchronize(force = false)
    }

    private fun synchronize(force: Boolean, installationId: String? = null) {
        val app = application as KodosiApplication
        if (!app.preferences.state.value.notifications || !app.notifications.hasAccount) return
        try {
            PushWorker.enqueue(app)
        } catch (failure: Exception) {
            Log.w("Kodosi", "Could not schedule push registration.", failure)
        }
        Handler(Looper.getMainLooper()).post {
            app.model.updatePush(force, installationId)
        }
    }

    companion object {
        private const val REGISTRATION_TIMEOUT_MS = 15_000L
        private val waiting = AtomicReference<CompletableDeferred<String>?>(null)

        /** The ID of this installation, or null when the service did not give one in time. */
        internal suspend fun register(): String? {
            val messaging = FirebaseMessaging.getInstance()
            val pending = CompletableDeferred<String>()
            waiting.getAndSet(pending)?.cancel()
            val id = try {
                messaging.register().await()
                withTimeoutOrNull(REGISTRATION_TIMEOUT_MS) { pending.await() }
            } finally {
                waiting.compareAndSet(pending, null)
            } ?: return null
            // Enabling auto-init waits for the installation ID, which Play services refuses on the main thread.
            withContext(Dispatchers.IO) {
                if (!messaging.isAutoInitEnabled) messaging.isAutoInitEnabled = true
            }
            return id
        }

        internal suspend fun unregister() {
            val messaging = FirebaseMessaging.getInstance()
            messaging.isAutoInitEnabled = false
            messaging.unregister().await()
        }
    }
}

object FirebaseConfiguration {
    val available: Boolean get() = BuildConfig.FIREBASE_APPLICATION_ID.isNotEmpty()

    fun initialize(context: Context) {
        if (!available) return
        FirebaseApp.initializeApp(
            context,
            FirebaseOptions.Builder()
                .setApplicationId(BuildConfig.FIREBASE_APPLICATION_ID)
                .setApiKey(BuildConfig.FIREBASE_API_KEY)
                .setProjectId(BuildConfig.FIREBASE_PROJECT_ID)
                .setGcmSenderId(BuildConfig.FIREBASE_SENDER_ID)
                .build()
        )
    }
}
