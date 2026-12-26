package com.kodosi.mobile.sessions

import com.kodosi.mobile.canvas.Canvas
import com.kodosi.mobile.canvas.screen.DesktopState
import com.kodosi.mobile.launcher.AgentLive
import com.kodosi.mobile.launcher.AgentSettings
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** What a session wants from the person, for the sign beside its name. */
@Serializable
enum class SessionSign { HAND, QUESTION, KEY, DONE, FAILED, CHANGED }

@Serializable
data class BranchChanges(val added: Int, val removed: Int) {
    val short get() = "+$added \u2212$removed"
}

/** Where the shell of a session works when that is not its own computer, and whether it works as root. */
@Serializable
data class ShellContext(val place: Place? = null, val root: Boolean = false) {
    @Serializable
    data class Place(val kind: Kind, val name: String)

    @Serializable
    enum class Kind { REMOTE, CONTAINER, VM }
}

@Serializable
data class RuntimeSession(
    val id: String,
    val incarnationId: String,
    val name: String,
    val program: String? = null,
    val programAccount: Int? = null,
    val programSettings: AgentSettings? = null,
    val programLive: AgentLive? = null,
    val programPending: AgentSettings? = null,
    val context: ShellContext? = null,
    val workingDir: String? = null,
    val repositoryDir: String? = null,
    val ownerUserId: String? = null,
    val ownerName: String? = null,
    val hostDeviceId: String? = null,
    val hostName: String? = null,
    val isOwner: Boolean = false,
    val status: Status,
    val connectionState: Connection,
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
    /** The window that its agent uses. Only the owner of the session gets it. */
    val window: DesktopState? = null,
    val face: SessionFace? = null,
    val shownFace: SessionFace = SessionFace.TERMINAL,
    val startingChat: Boolean = false,
    val helpers: Int = 0,
    val look: TerminalLook = TerminalLook.DARK,
    // What a person can do with the session and how it reads. The engine works these out.
    val isConnected: Boolean = false,
    val canOpen: Boolean = false,
    val canControl: Boolean = false,
    val canClose: Boolean = false,
    /** Its owner shares it with this person alone. What a project shares goes with the project. */
    val canLeave: Boolean = false,
    /** Its agent, or Dosi, takes a question about what is on the canvas. */
    val canAsk: Boolean = false,
    /** A person can name it to Dosi: its agent works there, and Dosi reaches it. */
    val canMention: Boolean = false,
    val offersContinue: Boolean = false,
    val waitsForConnection: Boolean = false,
    val hostOffline: Boolean = false,
    /** This device has no connection, so nobody here knows how the session is. */
    val unreachable: Boolean = false,
    val isTroubled: Boolean = false,
    /** Only this person uses it, so an agent may work with the windows of its computer. */
    val hasPrivateDesktop: Boolean = false,
    val hostLabel: String = "",
    val statusLabel: String = "",
    /** What stands under its name in a list, while that matters more than what its agent does. */
    val condition: Condition? = null,
    /** What a person who has it open must know: no connection, its computer is offline, or typed words did not go in. */
    val notice: String? = null,
    val folderName: String? = null,
    /** What its agent does, when that is worth the first line. */
    val summary: String? = null,
    val changes: BranchChanges? = null,
    val dosi: Boolean = false
) {
    @Serializable
    enum class Status { RUNNING, RECONNECTING, OFFLINE, CLOSING }

    @Serializable
    enum class Waiting { BLOCKED, DONE, ERROR }

    @Serializable
    enum class Connection { LOCAL, CONNECTING, CONNECTED, OFFLINE, BLOCKED }

    /** Why a person cannot use it as usual. [wrong] means that something is wrong, otherwise it is on its way. */
    @Serializable
    data class Condition(val words: String, val wrong: Boolean)

    val isShared: Boolean get() = projectId != null || (isOwner && sharedWith.isNotEmpty())

    val needsUser: Boolean get() = waiting == Waiting.BLOCKED
    val unseen: Boolean get() = attention || unread

    val agent: AgentKind get() = AgentKind.of(program)

    /** What a person writes for it goes into its chat, and otherwise into its terminal. */
    val chats: Boolean get() = face != null && shownFace == SessionFace.CHAT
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
        fun of(program: String?): AgentKind = entries.firstOrNull { it.name.lowercase() == program } ?: SHELL

        fun named(agent: String?): AgentKind {
            val name = agent?.lowercase().orEmpty()
            return entries.firstOrNull { it.isAgent && name.contains(it.name.lowercase()) } ?: SHELL
        }
    }
}
