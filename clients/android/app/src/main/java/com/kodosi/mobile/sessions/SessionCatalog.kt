package com.kodosi.mobile.sessions

import java.text.Collator
import java.text.Normalizer

enum class StatusForm { CHANGED, HAND, QUESTION, KEY, DONE, FAILED }

val RuntimeSession.unseen: Boolean get() = attention || unread

fun RuntimeSession.sign(unseen: Boolean = this.unseen): StatusForm? = when (waitState) {
    ProgramStatus.State.BLOCKED -> when (programStatus?.kind) {
        ProgramStatus.Kind.QUESTION -> StatusForm.QUESTION
        ProgramStatus.Kind.AUTH -> StatusForm.KEY
        ProgramStatus.Kind.PERMISSION, null -> StatusForm.HAND
    }

    ProgramStatus.State.DONE -> if (unseen) StatusForm.DONE else null

    ProgramStatus.State.ERROR -> if (unseen) StatusForm.FAILED else null

    else -> if (unseen) StatusForm.CHANGED else null
}

data class SessionGroup(val place: Place, val sessions: List<RuntimeSession>) {
    sealed interface Place {
        val id: String
        val name: String

        data class Computer(override val id: String, override val name: String) : Place

        data class Friend(override val id: String, override val name: String) : Place
    }

    val away: Boolean get() = sessions.isNotEmpty() && sessions.all { it.hostOffline }
}

object SessionCatalog {
    fun groups(sessions: List<RuntimeSession>, unknownComputer: String, sharedWithYou: String): List<SessionGroup> {
        val computers = LinkedHashMap<String, Pair<String, MutableList<RuntimeSession>>>()
        val friends = LinkedHashMap<String, Pair<String, MutableList<RuntimeSession>>>()
        for (session in sessions) {
            if (session.isOwner) {
                val name = session.hostName ?: session.ownerName ?: unknownComputer
                computers.getOrPut(session.hostDeviceId ?: name) { name to mutableListOf() }.second += session
            } else {
                val name = session.ownerName ?: sharedWithYou
                friends.getOrPut(session.ownerUserId ?: name) { name to mutableListOf() }.second += session
            }
        }
        return sorted(computers).map { (id, entry) ->
            SessionGroup(SessionGroup.Place.Computer(id, entry.first), entry.second)
        } +
            sorted(friends).map { (id, entry) ->
                SessionGroup(SessionGroup.Place.Friend(id, entry.first), entry.second)
            }
    }

    fun folders(sessions: List<RuntimeSession>): List<Pair<String?, List<RuntimeSession>>> = sessions.groupBy {
        it.repositoryDir?.takeIf(String::isNotEmpty) ?: it.workingDir
    }.toList().sortedWith(compareBy(nullsLast()) { it.first })

    /** Finds the words in what a row shows, whatever their case and accents. */
    fun matching(sessions: List<RuntimeSession>, query: String, name: (AgentKind) -> String): List<RuntimeSession> {
        val words = query.trim().plain()
        if (words.isEmpty()) return sessions
        return sessions.filter { session ->
            listOfNotNull(
                session.name,
                session.activity,
                session.hostName,
                session.ownerName,
                session.projectName,
                session.folderName,
                session.repositoryDir?.takeIf(String::isNotEmpty)?.let(::lastName),
                name(session.agent)
            )
                .any { words in it.plain() }
        }
    }

    private fun String.plain(): String {
        // The Japanese sound marks make another letter. Accents do not.
        val letters = Normalizer.normalize(this, Normalizer.Form.NFD)
            .filter { it.category != CharCategory.NON_SPACING_MARK || it in "\u3099\u309A" }
        return Normalizer.normalize(letters, Normalizer.Form.NFC).uppercase()
    }

    private fun <T> sorted(groups: Map<String, Pair<String, T>>): List<Pair<String, Pair<String, T>>> =
        groups.entries.sortedWith(byName({ it.value.first }, { it.key })).map { it.key to it.value }
}

private fun <T> byName(name: (T) -> String, id: (T) -> String): Comparator<T> {
    val collator = Collator.getInstance().apply { strength = Collator.SECONDARY }
    return Comparator { left, right ->
        collator.compare(name(left), name(right)).takeIf { it != 0 } ?: id(left).compareTo(id(right))
    }
}
