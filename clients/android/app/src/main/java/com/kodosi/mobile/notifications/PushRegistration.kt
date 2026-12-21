package com.kodosi.mobile.notifications

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.fields
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

class PushRegistration(
    private val commands: CommandSink,
    private val scope: CoroutineScope,
    private val register: suspend () -> String,
    private val unregister: suspend () -> Unit
) {
    private data class Target(val user: String?, val epoch: Long, val enabled: Boolean)
    private data class Outcome(val version: Long, val success: Boolean)

    private var target: Target? = null
    private var reported: String? = null
    private var version = 0L
    private var worker: Job? = null
    private val outcome = MutableStateFlow(Outcome(0, true))
    val issue: StateFlow<String?>
        field = MutableStateFlow<String?>(null)

    fun update(user: String?, epoch: Long, enabled: Boolean, force: Boolean = false, registered: String? = null): Long {
        val next = Target(user, epoch, enabled && user != null)
        if (next != target || force) {
            target = next
            reported = registered?.takeIf { next.enabled }
            version += 1
            issue.value = null
        }
        val last = outcome.value
        if (worker?.isActive != true && (last.version != version || !last.success)) {
            worker = scope.launch { synchronize() }
        }
        return version
    }

    fun stop() {
        worker?.cancel()
        worker = null
        target = null
        reported = null
        issue.value = null
        outcome.value = Outcome(++version, false)
    }

    suspend fun await(version: Long): Boolean = outcome.first { it.version >= version }.success

    private fun Target.current() = epoch == commands.accountEpoch && (user == null || user == commands.accountUserId)

    private suspend fun synchronize() {
        while (true) {
            val next = target ?: return
            val pending = version
            val given = reported
            reported = null
            try {
                val id = if (next.enabled && next.current()) given ?: register() else null
                if (pending != version) continue
                if (!next.current()) {
                    outcome.value = Outcome(pending, false)
                    return
                }
                if (id != null) {
                    commands.request("push.register", fields("platform" to "fcm", "token" to id))
                } else {
                    try {
                        if (next.user != null) commands.request("push.unregister")
                    } finally {
                        unregister()
                    }
                }
                if (pending != version) continue
                issue.value = null
                outcome.value = Outcome(pending, true)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                if (pending != version) continue
                issue.value = failure.localizedMessage ?: failure.javaClass.simpleName
                outcome.value = Outcome(pending, false)
            }
            if (pending == version) return
        }
    }
}
