package com.kodosi.mobile.notifications

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.fields
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** Registers this phone for the alerts of an account, or takes it off. One at a time, and only the newest wish counts. */
class PushRegistration(
    private val commands: CommandSink,
    private val scope: CoroutineScope,
    private val register: suspend () -> String,
    private val unregister: suspend () -> Unit
) {
    private data class Target(val user: String?, val epoch: Long, val enabled: Boolean)

    private var target: Target? = null
    private var attempt: Deferred<Boolean>? = null
    val issue: StateFlow<String?>
        field = MutableStateFlow<String?>(null)

    /** Answers whether it worked. */
    fun update(
        user: String?,
        epoch: Long,
        enabled: Boolean,
        force: Boolean = false,
        registered: String? = null
    ): Deferred<Boolean> {
        val next = Target(user, epoch, enabled && user != null)
        val before = attempt
        if (before != null && next == target && !force && issue.value == null) return before
        target = next
        issue.value = null
        return scope.async {
            before?.join()
            synchronize(next, registered)
        }.also { attempt = it }
    }

    /** What is under way ends without a word. */
    fun stop() {
        target = null
        issue.value = null
    }

    private fun Target.current() =
        this === target && epoch == commands.accountEpoch && (user == null || user == commands.accountUserId)

    private suspend fun synchronize(next: Target, registered: String?): Boolean = try {
        val id = if (next.enabled && next.current()) registered ?: register() else null
        val current = next.current()
        if (current && id != null) {
            commands.request("push.register", fields("platform" to "fcm", "token" to id))
        } else if (current) {
            try {
                if (next.user != null) commands.request("push.unregister")
            } finally {
                unregister()
            }
        }
        current
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (failure: Exception) {
        if (next === target) issue.value = failure.localizedMessage ?: failure.javaClass.simpleName
        false
    }
}
