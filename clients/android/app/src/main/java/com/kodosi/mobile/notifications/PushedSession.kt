package com.kodosi.mobile.notifications

import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.SessionSign
import kotlin.uuid.Uuid

/** What a push says of a session. It comes without the runtime, so the app reads the sign out of it itself. */
data class PushedSession(val session: String, val agent: AgentKind, val sign: SessionSign, val sound: Boolean) {
    companion object {
        fun list(text: String): List<PushedSession> = text.split(' ').mapNotNull(::entry).distinctBy { it.session }

        private fun entry(text: String): PushedSession? {
            val parts = text.split(':')
            if (parts.size != 5) return null
            val (session, agent, state, kind, sound) = parts
            if (Uuid.parseHexDashOrNull(session) == null) return null
            val sign = when (state) {
                "blocked" -> when (kind) {
                    "question" -> SessionSign.QUESTION
                    "auth" -> SessionSign.KEY
                    else -> SessionSign.HAND
                }

                "done" -> SessionSign.DONE

                "error" -> SessionSign.FAILED

                else -> return null
            }
            return PushedSession(session, AgentKind.of(agent), sign, sound == "1")
        }
    }
}
