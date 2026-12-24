import KodosiBridge
import KodosiDesign
import SwiftUI

/// A question about a session, or the sheet that renames it.
struct SessionPrompt: Equatable {
    enum Kind { case rename, close, offline, leave }

    let kind: Kind
    let session: RuntimeSession

    static func rename(_ session: RuntimeSession) -> Self { Self(kind: .rename, session: session) }
    static func leave(_ session: RuntimeSession) -> Self { Self(kind: .leave, session: session) }
    /// One whose computer is away can also hide until it is back.
    static func closing(_ session: RuntimeSession) -> Self { Self(kind: session.hostOffline ? .offline : .close, session: session) }
}

private struct SessionPrompts: ViewModifier {
    @Environment(SessionStore.self) private var sessions
    @Binding var prompt: SessionPrompt?
    let onEnd: () -> Void

    private func asks(_ kind: SessionPrompt.Kind) -> Binding<Bool> {
        Binding(get: { prompt?.kind == kind }, set: { if !$0 { prompt = nil } })
    }

    private var renaming: Binding<RuntimeSession?> {
        Binding(get: { prompt?.kind == .rename ? prompt?.session : nil }, set: { if $0 == nil { prompt = nil } })
    }

    func body(content: Content) -> some View {
        content
            .sheet(item: renaming) { session in
                RenameSheet(title: "Rename session", field: "Name", name: session.name, identifier: "terminal.rename") { name in
                    sessions.rename(session, to: name)
                }
            }
            .confirmationDialog(
                prompt.map { String(localized: "Close \($0.session.name)?") } ?? "",
                isPresented: asks(.close),
                titleVisibility: .visible,
                presenting: prompt,
            ) { current in
                Button("Close session", role: .destructive) {
                    sessions.close(current.session)
                    onEnd()
                }
                .accessibilityIdentifier("terminal.close.confirm")
            } message: { _ in
                Text("Its programs stop.")
            }
            .confirmationDialog(
                prompt.map { String(localized: "\($0.session.hostLabel) is offline") } ?? "",
                isPresented: asks(.offline),
                titleVisibility: .visible,
                presenting: prompt,
            ) { current in
                Button("Hide until it's back") {
                    sessions.hide(current.session)
                    onEnd()
                }
                .accessibilityIdentifier("terminal.offline.hide")
                Button("Close forever", role: .destructive) {
                    sessions.close(current.session)
                    onEnd()
                }
                .accessibilityIdentifier("terminal.offline.close")
            }
            .confirmationDialog(
                prompt.map { String(localized: "Leave \($0.session.name)?") } ?? "",
                isPresented: asks(.leave),
                titleVisibility: .visible,
                presenting: prompt,
            ) { current in
                Button("Leave", role: .destructive) {
                    sessions.leave(current.session)
                    onEnd()
                }
                .accessibilityIdentifier("terminal.leave.confirm")
            } message: { _ in
                Text("You lose access until the owner shares it again. The session keeps running.")
            }
    }
}

extension View {
    func sessionPrompts(_ prompt: Binding<SessionPrompt?>, onEnd: @escaping () -> Void = {}) -> some View {
        modifier(SessionPrompts(prompt: prompt, onEnd: onEnd))
    }
}

/// The ways out of a session, in the menus of its row and of its page.
struct SessionEndKeys: View {
    let session: RuntimeSession
    @Binding var prompt: SessionPrompt?

    var body: some View {
        if session.canLeave {
            Button("Leave", icon: .leave, role: .destructive) { prompt = .leave(session) }
                .accessibilityIdentifier("terminal.menu.leave")
        }
        if session.canClose {
            Button("Close session", icon: .close, role: .destructive) { prompt = .closing(session) }
                .accessibilityIdentifier("terminal.menu.close")
        }
    }
}

extension RuntimeSession {
    var canLeave: Bool {
        !isOwner && projectId == nil
    }
}
