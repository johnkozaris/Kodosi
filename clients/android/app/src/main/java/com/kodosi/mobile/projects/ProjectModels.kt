package com.kodosi.mobile.projects

import com.kodosi.mobile.people.Person
import kotlinx.serialization.Serializable

@Serializable
data class Project(
    val id: String,
    val name: String,
    val ownerUserId: String,
    val unread: Boolean = false,
    /** How many messages of others the person did not see. */
    val newMessages: Int = 0
)

@Serializable
data class ProjectNews(val id: String, val unread: Boolean, val newMessages: Int)

@Serializable
data class ProjectInvitation(val id: String, val projectId: String, val projectName: String, val inviterName: String)

@Serializable
data class ProjectMember(
    val userId: String,
    val handle: String,
    val displayName: String,
    val isOwner: Boolean = false,
    val friendOnlyTerminals: Int = 0
) {
    val name: String get() = displayName.ifBlank { handle }
    val person: Person get() = Person(userId, handle, displayName)
}

@Serializable
data class ProjectMessage(
    val id: String,
    val position: Long,
    val authorId: String,
    val authorName: String,
    val agent: String? = null,
    val terminalId: String? = null,
    val text: String,
    val createdAt: String,
    val deleted: Boolean = false
) {
    fun isOwn(userId: String?): Boolean = agent == null && authorId == userId

    fun deletable(userId: String?): Boolean = !deleted && authorId == userId
}

@Serializable
data class ProjectTask(
    val id: String,
    val version: Long,
    val title: String,
    val description: String,
    val closed: Boolean = false,
    val assignedTo: String? = null,
    val assignedName: String? = null,
    val note: String? = null,
    val issue: ProjectIssue? = null
)

@Serializable
data class ProjectRepository(val id: String, val name: String, val url: String)

@Serializable
data class ProjectIssue(val url: String)

@Serializable
data class ProjectSnapshot(
    val projectId: String,
    val messages: List<ProjectMessage> = emptyList(),
    val tasks: List<ProjectTask> = emptyList(),
    val repositories: List<ProjectRepository> = emptyList(),
    val hasOlder: Boolean = false,
    val historyTrimmed: Boolean = false,
    val replacements: List<ProjectMessage> = emptyList(),
    val clearedPosition: Long = 0,
    val sequence: Long = 0
) {
    fun merging(previous: ProjectSnapshot): ProjectSnapshot {
        val cleared = maxOf(previous.clearedPosition, clearedPosition)
        val kept = previous.messages.associateByTo(mutableMapOf()) { it.id }
        for (message in messages) {
            if (kept[message.id]?.deleted != true) kept[message.id] = message
        }
        for (change in replacements) {
            if (change.id in kept) kept[change.id] = change
        }
        val latest = previous.tasks.associateByTo(mutableMapOf()) { it.id }
        for (task in tasks) {
            if ((latest[task.id]?.version ?: 0) <= task.version) latest[task.id] = task
        }
        // Both live snapshots and history pages carry a full repository list.
        val newest = if (sequence > previous.sequence) this else previous
        return newest.copy(
            messages = kept.values.filter { it.position > cleared }.sortedBy { it.position },
            replacements = emptyList(),
            tasks = latest.values.sortedBy { it.id },
            hasOlder = previous.hasOlder && hasOlder,
            historyTrimmed = previous.historyTrimmed || historyTrimmed,
            clearedPosition = cleared
        )
    }
}

data class ProjectDetail(val project: Project, val members: List<ProjectMember>)

data class ProjectsState(
    val projects: List<Project> = emptyList(),
    val invitations: List<ProjectInvitation> = emptyList(),
    val listsRead: Int = 0,
    val projectsTruncated: Boolean = false,
    val invitationsTruncated: Boolean = false,
    val snapshots: Map<String, ProjectSnapshot> = emptyMap(),
    val details: Map<String, ProjectDetail> = emptyMap()
) {
    val loaded: Boolean get() = listsRead > 0
    val truncated: Boolean get() = projectsTruncated || invitationsTruncated
    val badge: Int get() = invitations.size + projects.count { it.unread }
}
