package com.kodosi.mobile.sessions

import com.kodosi.mobile.canvas.Canvas
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** What a session wants from the person, for the sign beside its name. */
@Serializable
enum class SessionSign { HAND, QUESTION, KEY, DONE, FAILED, CHANGED }

@Serializable
data class BranchChanges(val added: Int, val removed: Int)

@Serializable
data class RuntimeSession(
    val id: String,
    val incarnationId: String,
    val kind: Kind,
    val name: String,
    val program: String? = null,
    val programAccount: Int? = null,
    val programSettings: AgentSettings? = null,
    val programLive: AgentLive? = null,
    val programPending: AgentSettings? = null,
    val workingDir: String? = null,
    val repositoryDir: String? = null,
    val ownerUserId: String? = null,
    val ownerName: String? = null,
    val hostDeviceId: String? = null,
    val hostName: String? = null,
    val isOwner: Boolean = false,
    val status: Status,
    val connectionState: Connection,
    val stalled: Boolean = false,
    val direct: Boolean = false,
    val showsScreen: Boolean = false,
    @SerialName("working")
    val isWorking: Boolean,
    val waiting: Waiting? = null,
    val activity: String? = null,
    val message: String? = null,
    val projectName: String? = null,
    val attention: Boolean = false,
    val unread: Boolean = false,
    val sign: SessionSign? = null,
    /** It cannot go on without this person. */
    val needsYou: Boolean = false,
    val hidden: Boolean = false,
    val projectId: String? = null,
    val sharedWith: List<String> = emptyList(),
    /** Everybody who is in it now. */
    val connectedUsers: List<String> = emptyList(),
    val restoredFrom: String? = null,
    val canvas: Canvas? = null,
    val face: SessionFace? = null,
    val shownFace: SessionFace = SessionFace.TERMINAL,
    val startingChat: Boolean = false,
    val helpers: Int = 0,
    val look: TerminalLook = TerminalLook.DARK,
    val stopped: Boolean = false,
    val changes: BranchChanges? = null,
    val dosi: Boolean = false
) {
    @Serializable
    enum class Kind { LOCAL, REMOTE }

    @Serializable
    enum class Status { RUNNING, RECONNECTING, OFFLINE, CLOSING }

    @Serializable
    enum class Waiting { BLOCKED, DONE, ERROR }

    @Serializable
    enum class Connection { LOCAL, CONNECTING, CONNECTED, OFFLINE, BLOCKED }

    val isConnected: Boolean get() = connectionState == Connection.LOCAL || connectionState == Connection.CONNECTED
    val canControl: Boolean get() = isConnected && status == Status.RUNNING
    val asks: Boolean get() = if (dosi) isConnected else canControl && agent.isAgent

    val offersContinue: Boolean get() = stopped && canControl && !isWorking
    val waitsForConnection: Boolean
        get() = kind == Kind.REMOTE && isConnected && (status == Status.RECONNECTING || stalled)
    val isShared: Boolean get() = projectId != null || (isOwner && sharedWith.isNotEmpty())
    val canOpen: Boolean get() = status != Status.CLOSING && connectionState != Connection.BLOCKED
    val hostOffline: Boolean get() = kind == Kind.REMOTE && status == Status.OFFLINE
    val isTroubled: Boolean
        get() = connectionState == Connection.BLOCKED || status == Status.OFFLINE ||
            (connectionState == Connection.OFFLINE && message != null)

    fun unreachable(online: Boolean): Boolean = !online && kind == Kind.REMOTE && connectionState != Connection.BLOCKED

    val needsUser: Boolean get() = waiting == Waiting.BLOCKED
    val unseen: Boolean get() = attention || unread

    val agent: AgentKind get() = AgentKind.of(program)

    val folderName: String? get() = workingDir?.let(::lastName)
}

fun lastName(path: String): String =
    path.trimEnd('/', '\\').substringAfterLast('/').substringAfterLast('\\').ifEmpty { path }

@Serializable
enum class SessionFace { TERMINAL, CHAT }

@Serializable
enum class TerminalLook { DARK, LIGHT }

enum class AgentKind {
    CLAUDE,
    CODEX,
    COPILOT,
    CURSOR,
    OPENCODE,
    ANTIGRAVITY,
    SHELL
    ;

    val isAgent: Boolean get() = this != SHELL

    companion object {
        fun of(program: String?): AgentKind = when (program) {
            "cursor-agent" -> CURSOR
            "agy" -> ANTIGRAVITY
            null -> SHELL
            else -> entries.firstOrNull { it.name.lowercase() == program } ?: SHELL
        }

        fun named(agent: String?): AgentKind {
            val name = agent?.lowercase().orEmpty()
            return entries.firstOrNull { it.isAgent && name.contains(it.name.lowercase()) } ?: SHELL
        }
    }
}
