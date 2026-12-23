package com.kodosi.mobile.sessions

import kotlinx.serialization.Serializable

/** The sessions of one computer in the list. The runtime decides where each session stands. */
@Serializable
data class SessionComputer(
    /** Null for the computer that the app runs on. */
    val deviceId: String? = null,
    val title: String? = null,
    /** Whose it is, if it is not the person's own. */
    val owner: Owner? = null,
    /** None of its sessions can be reached now. */
    val away: Boolean,
    val canStart: Boolean,
    val folders: List<SessionFolder>
) {
    @Serializable
    data class Owner(val userId: String, val name: String)
}

/** The sessions that work in one folder of a computer. */
@Serializable
data class SessionFolder(
    val id: String,
    /** Null for the sessions whose folder nobody knows. */
    val directory: String? = null,
    val name: String? = null,
    val sessionIds: List<String>
)

/** The list with only these sessions, and without the folders and computers that have none of them. */
fun List<SessionComputer>.keeping(shown: (String) -> Boolean): List<SessionComputer> = mapNotNull { computer ->
    val folders = computer.folders.map { it.copy(sessionIds = it.sessionIds.filter(shown)) }
        .filter { it.sessionIds.isNotEmpty() }
    if (folders.isEmpty()) null else computer.copy(folders = folders)
}
