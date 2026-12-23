package com.kodosi.mobile

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.fields
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

internal class ActivityReport(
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

    fun report(state: String) {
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
