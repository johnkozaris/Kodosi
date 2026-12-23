import KodosiBridge
import KodosiDesign
import KodosiLinks
import SwiftUI

struct ProjectConversationView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let projectId: String
    let detail: ProjectDetail
    let state: ProjectViewState
    let workspace: ProjectWorkspace
    @State private var copied = false
    @State private var confirmingClear = false

    private var messages: [ProjectMessage] {
        deps.projects.snapshots[projectId]?.messages ?? []
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Text("Chat").appTextStyle(.subhead).foregroundStyle(theme.colors.ink)
                Spacer()
                Button(action: copyInvite) {
                    Label(copied ? String(localized: "Copied. Paste it to your agent") : String(localized: "Bring an agent"),
                          icon: copied ? .check : .agent)
                        .contentTransition(.symbolEffect(.replace))
                }
                .buttonStyle(.kodosi(copied ? .tinted : .ghost, size: .small))
                .help("Copy an invite that tells an agent how to join this project")
                .accessibilityLabel(Text("Copy agent instructions")).accessibilityIdentifier("project.agent.instructions")
                .onHover { inside in
                    if !inside {
                        copied = false
                    }
                }
                Menu {
                    Button("Clear chat…", role: .destructive) { confirmingClear = true }
                        .disabled(messages.isEmpty)
                } label: {
                    Image(icon: .more).font(.system(size: 12, weight: .semibold)).foregroundStyle(theme.colors.inkMuted)
                        .frame(width: 26, height: 26).contentShape(Circle())
                }
                .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize()
                .help("Chat options")
                .accessibilityLabel(Text("Chat options"))
                .accessibilityIdentifier("project.conversation.options")
            }
            .padding(.leading, 16).padding(.trailing, 8).frame(height: 46)
            if let snapshot = deps.projects.snapshots[projectId] {
                ProjectConversation(projectId: projectId, snapshot: snapshot, steps: steps)
            } else if let failure = state.readFailure {
                ProjectRecovery(message: failure) { Task { await deps.projects.read(projectId) } }
            } else {
                ProjectSkeleton()
            }
        }
        .raised(Radius.xl, fill: theme.colors.sheet)
        .confirmationDialog("Clear the chat for you?", isPresented: $confirmingClear, titleVisibility: .visible) {
            Button("Clear chat", role: .destructive, action: clear)
        } message: { Text("The messages up to now disappear from all your devices. Everyone else keeps them.") }
        .animation(theme.motion.snappy, value: copied)
        .environment(\.openURL, OpenURLAction { url in
            guard let id = ProjectMentions.terminalId(in: url) else {
                return ExternalOpen.openIfIsolated(url) ? .handled : .systemAction
            }
            if deps.session(id) != nil {
                workspace.shownSection = 0
                workspace.selectedTerminal = id
                deps.activateSession(id, inProject: projectId)
            }
            return .handled
        })
    }

    private var steps: [ProjectWelcome.Step] {
        [
            .init(title: "Invite people", symbol: .personAdd, tint: TileTint.blue, done: detail.members.count > 1) {
                workspace.peopleVisible = true
            },
            .init(title: "Add a session", symbol: .terminal, tint: TileTint.graphite, done: deps.sessions.ofProject[projectId] != nil) {
                deps.openLauncher(projectId: projectId)
            },
            .init(title: copied ? "Copied. Paste it to your agent" : "Bring an agent in", symbol: .agent, tint: TileTint.orange, done: copied,
                  action: copyInvite),
        ]
    }

    private func clear() {
        deps.commands.attempt { [projects = deps.projects] in try await projects.clearConversation(projectId) }
    }

    private func copyInvite() {
        let path = (Bundle.main.executablePath ?? "kodosi").replacingOccurrences(of: "'", with: "'\"'\"'")
        Pasteboard.copy("""
        Read `'\(path)' skill`, then use \
        `'\(path)' --json project --project \(projectId) context`.
        Use this executable for the skill's kodosi commands. You can read and post updates, \
        create and pick up tasks, and share results for this work.
        """)
        copied = true
    }
}
