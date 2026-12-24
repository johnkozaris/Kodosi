import KodosiBridge
import KodosiDesign
import SwiftUI

struct SignInView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    var title: LocalizedStringKey = "Sign in to work together"
    var message: LocalizedStringKey = "Your sessions stay on this Mac. Sign in to share them."

    private var account: AccountStore {
        deps.account
    }

    var body: some View {
        if let note = account.state.message {
            EmptyState(title: waits ? "Signing in again" : title, note: note) { TogetherArt() } actions: { actions }
        } else {
            EmptyState(title: title, message: message) { TogetherArt() } actions: { actions }
        }
    }

    /// The saved sign-in waits for something, and says for what.
    private var waits: Bool {
        account.state.step == .restoring && account.state.message != nil
    }

    private var actions: some View {
        VStack(spacing: 12) {
            if waits, deps.updateRequired, deps.updater.started {
                Button(deps.updater.actionTitle) { deps.updater.restart() }
                    .buttonStyle(.kodosi(.primary, size: .large)).accessibilityIdentifier("account.update")
            } else if waits {
                Button("Try again") { account.retryConnection() }
                    .buttonStyle(.kodosi(.primary, size: .large)).accessibilityIdentifier("account.retry")
            } else {
                Button(deps.signInPrompt ?? String(localized: "Sign in")) { deps.beginSignIn() }
                    .buttonStyle(.kodosi(.primary, size: .large)).disabled(account.signingIn)
                    .accessibilityIdentifier("account.signIn")
            }
            Label("Encrypted end to end", icon: .lock.fill).appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
        }
    }
}
