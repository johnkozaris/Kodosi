import KodosiBridge
import KodosiDesign
import SwiftUI
import UserNotifications

/// Offers notifications while an agent works or waits in front of the person.
struct NotificationOffer: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.scenePhase) private var scenePhase
    @AppStorage("notifications.offerDismissed") private var dismissed = false
    @State private var status: UNAuthorizationStatus?

    private var fits: Bool {
        guard scenePhase == .active, !deps.windows.notesFront, let session = deps.frontSessionId.flatMap(deps.session) else { return false }
        return session.agent.isAgent && (session.working || session.waiting != nil)
    }

    var body: some View {
        if !dismissed, fits {
            VStack(spacing: 0) {
                if status == .notDetermined || status == .denied {
                    HStack(spacing: 4) {
                        Button(action: enable) {
                            Label(status == .denied ? "Notifications off" : "Notify me", icon: .bell)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                        .tip(status == .denied ? "Open System Settings" : "When an agent needs you, finishes or fails")
                        .accessibilityIdentifier("sidebar.notifications")
                        IconButton(title: "Dismiss", symbol: .close, identifier: "sidebar.notifications.dismiss", size: 22) {
                            dismissed = true
                        }
                    }
                    .padding(.horizontal, 12).padding(.vertical, 4)
                }
            }
            .task { status = await deps.sessionNotifications.authorizationStatus() }
        }
    }

    private func enable() {
        if status == .denied {
            Privacy.openNotifications()
            return
        }
        guard status == .notDetermined, !dismissed else { return }
        dismissed = true
        Task {
            do {
                _ = try await deps.sessionNotifications.requestAuthorization()
            } catch {
                dismissed = false
                deps.commands.report(error)
            }
        }
    }
}
