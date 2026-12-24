package com.kodosi.mobile.sessions

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.TerminalRuntime
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.terminal.TerminalConnection
import kotlinx.coroutines.CoroutineScope

/** The terminals that a person has opened. The last ones they left stay ready, so coming back shows them at once. */
class SessionVisits(
    private val commands: CommandSink,
    private val sessions: SessionStore,
    private val scope: CoroutineScope,
    private val words: Words,
    private val shows: (String?) -> Unit
) {
    var runtime: TerminalRuntime? = null
    private val open = HashSet<TerminalConnection>()
    private val left = LinkedHashMap<String, TerminalConnection>()

    /** The terminal on the screen. */
    internal var visible by mutableStateOf<TerminalConnection?>(null)
        private set

    fun visit(sessionId: String): TerminalConnection? {
        val runtime = runtime ?: return null
        val terminal = left.remove(sessionId)
            ?: TerminalConnection(sessionId, runtime, commands, sessions, scope, words)
        open += terminal
        return terminal
    }

    internal fun show(terminal: TerminalConnection, shown: Boolean) {
        terminal.show(shown)
        if (!shown && visible !== terminal) return
        visible = terminal.takeIf { shown }
        shows(visible?.sessionId)
    }

    fun leave(terminal: TerminalConnection) {
        if (terminal !in open) return terminal.close()
        terminal.park()
        left.remove(terminal.sessionId)?.let(::close)
        left[terminal.sessionId] = terminal
        settle()
        while (left.size > KEPT) left.remove(left.keys.first())?.let(::close)
    }

    fun stopWatching(sessionId: String) {
        sessions.watch(sessionId, false)
        left[sessionId]?.park()
    }

    /** Closes what was left of a session that ended or became another one. */
    fun settle() {
        left.values.removeAll { terminal ->
            val session = sessions.session(terminal.sessionId)
            val gone = session == null || !terminal.keepsScreenOf(session)
            if (gone) close(terminal)
            gone
        }
    }

    fun closeLeft() {
        left.values.forEach(::close)
        left.clear()
    }

    /** The screens of an account that ended close their terminals themselves, when they go away. */
    fun reset() {
        closeLeft()
        open.forEach { show(it, false) }
        open.clear()
    }

    private fun close(terminal: TerminalConnection) {
        open -= terminal
        terminal.close()
    }

    private companion object {
        const val KEPT = 2
    }
}
