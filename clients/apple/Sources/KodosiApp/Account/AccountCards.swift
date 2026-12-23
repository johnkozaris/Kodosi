import KodosiBridge
import KodosiDesign
import SwiftUI

/// Who is signed in, and the way out.
public struct AccountCard: View {
    @Environment(AppCore.self) private var app
    @Environment(\.theme) private var theme
    @State private var signingOut = false

    public init() {}

    public var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                identity
                Spacer(minLength: 0)
                signOut
            }
            VStack(alignment: .leading, spacing: 14) {
                identity
                signOut
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .raised(Radius.xl)
        .asksToSignOut($signingOut)
    }

    private var identity: some View {
        HStack(spacing: 14) {
            PersonAvatar(name: app.account.selfName, size: 52, isSelf: true)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(app.account.selfName).appTextStyle(.title).foregroundStyle(theme.colors.ink).lineLimit(2)
                Label("Encrypted end to end", icon: .lock.fill).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("settings.account")
    }

    private var signOut: some View {
        Button("Sign out…") { signingOut = true }
            .buttonStyle(.kodosi(.secondary, size: .small))
            .accessibilityIdentifier("settings.account.signOut")
    }
}

public struct RecoveryKeyCard: View {
    @Environment(AppCore.self) private var app
    @Environment(\.theme) private var theme
    @State private var replacing = false

    public init() {}

    public var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("If you lose all your devices").appTextStyle(.subhead).foregroundStyle(theme.colors.inkMuted).padding(.leading, 4)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) {
                    words
                    Spacer(minLength: 8)
                    key
                }
                VStack(alignment: .leading, spacing: 12) {
                    words
                    key
                }
            }
            .padding(.horizontal, 16).padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .raised(Radius.lg)
        }
        .confirmationDialog("Make a new recovery key?", isPresented: $replacing, titleVisibility: .visible) {
            Button("Make a new key") { app.account.createRecoveryKey() }
                .accessibilityIdentifier("settings.devices.confirmRecoveryKey")
        } message: {
            Text("The recovery key that you have now stops working.")
        }
    }

    private var words: some View {
        Text("A recovery key approves a new device when you have no other device.")
            .appTextStyle(.footnote)
            .foregroundStyle(theme.colors.inkMuted)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var key: some View {
        let account = app.account
        return Button {
            if account.hasRecoveryKey {
                replacing = true
            } else {
                account.createRecoveryKey()
            }
        } label: {
            HStack(spacing: 8) {
                if account.creatingRecoveryKey {
                    Spinner(size: 12)
                }
                Text(account.hasRecoveryKey ? "Make a new key…" : "Make a recovery key")
            }
        }
        .buttonStyle(.kodosi(.secondary))
        .disabled(account.creatingRecoveryKey)
        .animation(theme.motion.snappy, value: account.creatingRecoveryKey)
        .accessibilityIdentifier("settings.devices.recoveryKey")
    }
}

/// Deletes the account. The person confirms it on a page of the server, which `open` shows again.
public struct AccountDeletion: View {
    @Environment(AppCore.self) private var app
    @Environment(\.theme) private var theme
    @State private var asking = false
    let open: (URL) -> Void

    public init(open: @escaping (URL) -> Void) {
        self.open = open
    }

    public var body: some View {
        if let deletion = app.account.deletion {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) {
                    words(deletion)
                    Spacer(minLength: 0)
                    keys(deletion)
                }
                VStack(alignment: .trailing, spacing: 12) {
                    words(deletion).frame(maxWidth: .infinity, alignment: .leading)
                    HStack(spacing: 8) { keys(deletion) }
                }
            }
            .padding(.horizontal, 16).padding(.vertical, 10)
            .raised(Radius.lg)
            .transition(AnyTransition.rise)
        } else {
            Button { asking = true } label: {
                Text("Delete my account…").foregroundStyle(theme.colors.danger)
            }
            .buttonStyle(.kodosi(.ghost, size: .small))
            .accessibilityIdentifier("settings.account.delete")
            .confirmationDialog("Delete your Kodosi account?", isPresented: $asking, titleVisibility: .visible) {
                Button("Delete Account", role: .destructive) { app.account.deleteAccount() }
                    .accessibilityIdentifier("settings.account.confirmDelete")
            } message: {
                Text(app.account.deletionSummary(projects: app.projects.entries, terminals: Self.sessions))
            }
        }
    }

    private func words(_ deletion: AccountStore.Deletion) -> some View {
        HStack(spacing: 10) {
            if deletion == .requested {
                Spinner(size: 14)
                Text("Opening the account page")
            } else {
                BreathingDot(color: theme.colors.danger)
                Text("Confirm the deletion on the account page.")
            }
        }
        .appTextStyle(.body).foregroundStyle(theme.colors.ink)
    }

    @ContentBuilder
    private func keys(_ deletion: AccountStore.Deletion) -> some View {
        if case let .confirming(page?) = deletion {
            Button("Open page") { open(page) }
                .buttonStyle(.kodosi(.secondary, size: .small))
                .accessibilityIdentifier("settings.account.deletionPage")
        }
        Button("Cancel") { app.account.cancelAccountDeletion() }
            .buttonStyle(.kodosi(.ghost, size: .small))
            .accessibilityIdentifier("settings.account.deletionCancel")
    }

    #if os(macOS)
        private static let sessions = String(localized: "Sessions on this Mac keep running. You cannot undo this.")
    #else
        private static let sessions = String(localized: "Sessions on your computers keep running. You cannot undo this.")
    #endif
}

private struct SignOutQuestion: ViewModifier {
    @Environment(AppCore.self) private var app
    @Binding var asking: Bool

    func body(content: Content) -> some View {
        content.confirmationDialog("Sign out?", isPresented: $asking, titleVisibility: .visible) {
            Button("Sign out", role: .destructive) { app.account.signOut() }
                .accessibilityIdentifier("settings.account.confirmSignOut")
        } message: {
            #if os(macOS)
                Text("Sharing ends. Sessions on this Mac keep running.")
            #else
                Text("Sessions on your computers keep running. Sign in again to use them here.")
            #endif
        }
    }
}

public extension View {
    func asksToSignOut(_ asking: Binding<Bool>) -> some View {
        modifier(SignOutQuestion(asking: asking))
    }
}
