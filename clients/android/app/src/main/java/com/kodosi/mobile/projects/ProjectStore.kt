package com.kodosi.mobile.projects

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.clippedUtf8
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.value
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject

class ProjectStore(private val commands: CommandSink, private val scope: CoroutineScope) {
    // A reply belongs to the membership that requested it, even if the person later rejoins.
    private class Membership {
        var seen = 0L
        var pendingDeletes: MutableMap<String, ProjectMessage>? = null
    }

    val state: StateFlow<ProjectsState>
        field = MutableStateFlow(ProjectsState())
    private val drafts = mutableMapOf<String, ProjectDraft>()
    private val memberships = mutableMapOf<String, Membership>()
    private var userId: String? = null
    private var reading: String? = null

    fun reset(userId: String?) {
        this.userId = userId
        state.value = ProjectsState()
        drafts.clear()
        memberships.clear()
        reading = null
    }

    fun project(id: String): Project? =
        state.value.projects.firstOrNull { it.id == id } ?: state.value.details[id]?.project

    fun receive(event: RuntimeEvent) {
        when (event.type) {
            "projects.snapshot" -> {
                val projects = event.value<List<Project>>("projects")
                val invitations = event.value<List<ProjectInvitation>>("invitations")
                val truncated = event.bool("projectsTruncated") == true
                val removed = !truncated && memberships.keys.retainAll(projects.map { it.id }.toSet())
                for (project in projects) {
                    if (project.id !in memberships) memberships[project.id] = Membership()
                }
                state.update {
                    val retained = if (removed) it.keepMemberships() else it
                    retained.copy(
                        projects = projects,
                        invitations = invitations,
                        listsRead = it.listsRead + 1,
                        projectsTruncated = truncated,
                        invitationsTruncated = event.bool("invitationsTruncated") == true
                    )
                }
            }

            "project.snapshot" -> apply(event.value("content"))

            "project.result" -> when (event.string("operation")) {
                "project.leave", "project.delete" -> {
                    val id = event.string("projectId") ?: return
                    if (memberships.remove(id) != null) state.update { it.keepMemberships() }
                }
            }
        }
    }

    private fun ProjectsState.keepMemberships() = copy(
        snapshots = snapshots.filterKeys(memberships::containsKey),
        details = details.filterKeys(memberships::containsKey)
    )

    private fun membership(id: String): Membership? {
        val catalog = state.value
        if (catalog.loaded && !catalog.projectsTruncated) return memberships[id]
        return memberships.getOrPut(id) { Membership() }
    }

    private fun apply(next: ProjectSnapshot) {
        if (next.projectId !in memberships) {
            if (state.value.loaded) return
            memberships[next.projectId] = Membership()
        }
        // A delete for a page in flight can precede both that page and another live snapshot.
        memberships[next.projectId]?.pendingDeletes?.let { next.replacements.associateByTo(it) { change -> change.id } }
        val draft = drafts[next.projectId]
        draft?.pending?.let { post ->
            if (next.messages.any { it.id == post.id && it.isOwn(userId) }) draft.finish(post.id)
        }
        state.update { it.withContent(next) }
    }

    private fun ProjectsState.withContent(content: ProjectSnapshot): ProjectsState {
        val next = snapshots[content.projectId]?.let(content::merging) ?: content
        return copy(snapshots = snapshots + (next.projectId to next))
    }

    fun refresh() = commands.perform("project.list")

    suspend fun open(id: String) {
        val membership = membership(id) ?: return
        val reply = commands.request("project.open", fields("projectId" to id))
        if (memberships[id] !== membership) return
        val detail = ProjectDetail(reply.value("project"), reply.value("members"))
        if (detail.project.id == id) state.update { it.copy(details = it.details + (id to detail)) }
    }

    suspend fun read(id: String, before: Long? = null) {
        val membership = membership(id) ?: return
        if (before == null) {
            act(id, fields("type" to "read"))
            return
        }
        if (membership.pendingDeletes != null) return
        val deletes = mutableMapOf<String, ProjectMessage>()
        membership.pendingDeletes = deletes
        val reply = try {
            act(id, fields("type" to "read", "before" to before))
        } finally {
            membership.pendingDeletes = null
        }
        if (memberships[id] !== membership || reply["content"] !is JsonObject) return
        val page = reply.value<ProjectSnapshot>("content")
        if (page.projectId != id) return
        state.update { it.withContent(page.copy(replacements = page.replacements + deletes.values)) }
    }

    fun startReading(id: String) {
        reading = id
        see(id, looking = true)
    }

    fun keepReading(id: String) {
        if (reading == id) see(id, looking = false)
    }

    fun stopReading(id: String) {
        if (reading == id) reading = null
    }

    private fun see(id: String, looking: Boolean) {
        val membership = memberships[id] ?: return
        val position = state.value.snapshots[id]?.messages?.lastOrNull()?.position ?: 0
        val sent = membership.seen
        val unreadLook = looking && state.value.projects.any { it.id == id && it.unread }
        if (position <= sent && !unreadLook) return
        val read = maxOf(position, sent)
        commands.perform("project.seen", fields("projectId" to id, "position" to read, "looking" to looking)) {
            membership.seen = read
        }
    }

    fun markUnread(id: String, unread: Boolean) {
        commands.perform("project.unread", fields("projectId" to id, "unread" to unread))
    }

    private suspend fun act(id: String, action: JsonObject, request: String = UuidV7.generate()): RuntimeEvent =
        commands.request("project.act", fields("requestId" to request, "projectId" to id, "action" to action))

    suspend fun delete(id: String, message: ProjectMessage) {
        act(id, fields("type" to "deleteMessage", "messageId" to message.id))
    }

    suspend fun clearChat(id: String) {
        act(id, fields("type" to "clearConversation"))
    }

    internal fun draft(id: String, text: String = "", unconfirmed: String? = null): ProjectDraft =
        drafts.getOrPut(id) { ProjectDraft(text, unconfirmed) }

    fun post(id: String) {
        val author = userId ?: return
        val draft = draft(id)
        val text = draft.words.text.toString().trim()
        if (text.isEmpty() || draft.submitted != null) return
        val request = UuidV7.generate()
        val name = state.value.details[id]?.members?.firstOrNull { it.userId == author }?.name ?: author
        draft.begin(ProjectMessage(request, 0, author, name, text = text, createdAt = Instant.now().toString()))
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                act(id, fields("type" to "post", "text" to text), request)
                draft.finish(request)
            } catch (error: RuntimeFailure) {
                draft.finish(request, error.localizedMessage.orEmpty())
            }
        }
    }

    suspend fun create(name: String): String {
        val id = UuidV7.generate()
        commands.request("project.create", fields("requestId" to id, "name" to name.trim()))
        return id
    }

    suspend fun respond(invitation: ProjectInvitation, accept: Boolean) {
        commands.request(
            if (accept) "project.invitation.accept" else "project.invitation.reject",
            fields("invitationId" to invitation.id)
        )
    }

    suspend fun invite(id: String, user: String) {
        commands.request("project.invite", fields("projectId" to id, "userId" to user))
    }

    suspend fun removeMember(id: String, user: String) {
        commands.request("project.removeMember", fields("projectId" to id, "userId" to user))
    }

    suspend fun rename(id: String, name: String) {
        commands.request("project.rename", fields("projectId" to id, "name" to name.trim()))
    }

    suspend fun leave(id: String, delete: Boolean) {
        commands.request(if (delete) "project.delete" else "project.leave", fields("projectId" to id))
    }

    suspend fun createTask(id: String, message: ProjectMessage) {
        val line = message.text.trim().lineSequence().first()
        val title = line.take(120).trimEnd { it.isHighSurrogate() }.clippedUtf8(256)
        createTask(id, title, message.text, emptySet())
    }

    suspend fun createTask(id: String, title: String, description: String, repositories: Set<String>) {
        act(
            id,
            fields(
                "type" to "createTask",
                "title" to title.trim(),
                "description" to description.trim(),
                "repositoryIds" to repositories.sorted()
            )
        )
    }

    suspend fun updateTask(id: String, task: ProjectTask, change: String, note: String? = null) {
        val action = fields("type" to "updateTask", "taskId" to task.id, "change" to change)
        act(id, if (note.isNullOrBlank()) action else JsonObject(action + fields("note" to note.trim())))
    }

    suspend fun addRepository(id: String, address: String) {
        act(id, fields("type" to "addRepository", "url" to address.trim()))
    }
}
