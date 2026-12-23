import KodosiBridge
import SwiftUI

extension View {
    /// Asks before a session ends. One whose computer is away can also hide until it is back.
    func asksToClose(_ session: RuntimeSession, _ asking: Binding<Bool>, close: @escaping () -> Void) -> some View {
        confirmationDialog("Close \(session.name)?", isPresented: asking.when(!session.hostOffline), titleVisibility: .visible) {
            Button("Close", role: .destructive, action: close)
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Its programs stop.")
        }
        .offlineChoice(asking.when(session.hostOffline), for: [session])
    }

    func offlineChoice(_ shown: Binding<Bool>, for sessions: [RuntimeSession]) -> some View {
        modifier(OfflineChoice(shown: shown, sessions: sessions))
    }
}

private struct OfflineChoice: ViewModifier {
    @Environment(AppDependencies.self) private var deps
    @Binding var shown: Bool
    let sessions: [RuntimeSession]

    func body(content: Content) -> some View {
        let name = shown ? sessions.first.map(deps.deviceLabels.host) : nil
        content.confirmationDialog("\(name ?? "") is offline", isPresented: $shown, titleVisibility: .visible) {
            Button("Hide until it's back") { sessions.forEach(deps.sessions.hide) }
                .keyboardShortcut(.defaultAction)
            Button("Close forever", role: .destructive) { deps.close(sessions) }
            Button("Cancel", role: .cancel) {}
        }
    }
}

private extension Binding<Bool> {
    func when(_ holds: Bool) -> Binding<Bool> {
        Binding(get: { wrappedValue && holds }, set: { if holds { wrappedValue = $0 } })
    }
}
