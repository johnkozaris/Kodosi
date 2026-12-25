package com.kodosi.mobile

import android.app.Application
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.NetworkWatch
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.fields
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Whether the app is in front, as the runtime hears it. A talk with Dosi keeps it awake in the background. */
internal class AppPresence(
    application: Application,
    private val commands: CommandSink,
    scope: CoroutineScope,
    private val talks: () -> Boolean
) {
    var inFront = false
        private set
    private var heard = false
    private val presence = Report("app.presence", commands, scope)
    private val lifecycle = Report("app.lifecycle", commands, scope)
    private val network = NetworkWatch(application) {
        if (heard) {
            report()
            commands.perform("app.network")
        }
    }

    /** The runtime is ready and knows nothing of it yet. */
    fun begin() {
        forget()
        heard = true
        report()
    }

    fun end() {
        heard = false
        network.watch(false)
        forget()
    }

    fun enter(inFront: Boolean) {
        if (this.inFront == inFront) return
        this.inFront = inFront
        report()
    }

    fun report() {
        if (!heard) return
        presence.send(if (inFront) "kodosi" else "away")
        val awake = inFront || talks()
        network.watch(awake)
        lifecycle.send(if (awake) "foreground" else "background")
    }

    private fun forget() {
        presence.reset()
        lifecycle.reset()
    }

    /** Says one thing until the runtime took it. */
    private class Report(
        private val operation: String,
        private val commands: CommandSink,
        private val scope: CoroutineScope
    ) {
        private var pending: Job? = null
        private var latest: String? = null

        fun reset() {
            pending?.cancel()
            pending = null
            latest = null
        }

        fun send(state: String) {
            if (state == latest) return
            pending?.cancel()
            latest = state
            pending = scope.launch(start = CoroutineStart.UNDISPATCHED) {
                for (wait in listOf(0L, 50L, 100L, 200L, 400L, 800L, 1600L)) {
                    if (wait != 0L) delay(wait)
                    try {
                        commands.request(operation, fields("state" to state))
                        return@launch
                    } catch (_: RuntimeFailure) {
                        // The native queue may be full or a sign-in change may have retired the reply.
                    }
                }
                latest = null
            }
        }
    }
}
