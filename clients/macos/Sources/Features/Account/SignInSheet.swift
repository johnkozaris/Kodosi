import KodosiBridge
import KodosiDesign
import SwiftUI

struct SignInSheet: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme

    private var account: AccountStore {
        deps.account
    }

    private var state: AccountState {
        account.state
    }

    /// Why the sign-in did not work.
    private var problem: String? {
        state.step == .signedOut ? state.message : nil
    }

    var body: some View {
        VStack(spacing: 26) {
            HStack {
                KodosiWordmark(size: 15)
                Spacer()
                IconButton(title: "Close", symbol: .close, identifier: "signIn.close") { deps.dismissSignIn() }
            }
            SignInTrack(completed: state.done, working: state.isUnderWay, device: ThisDevice.title, symbol: .computerMac)
            Group {
                if let problem {
                    ErrorNote(message: problem).accessibilityIdentifier("signIn.error")
                } else if state.isUntrusted {
                    DeviceTrustChoices(account: account, device: ThisDevice.name)
                } else if state.step == .ready {
                    VStack(spacing: 6) {
                        Text("You are in").appTextStyle(.title).foregroundStyle(theme.colors.ink)
                        Text("Share a session or make a project.").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    }
                } else if state.step == .browser {
                    VStack(spacing: 16) {
                        ProgressCaption(text: String(localized: "Continue in your browser"))
                        if account.signInPage != nil {
                            Button { deps.openSignInPage() } label: { Label("Open the browser again", icon: .open) }
                                .buttonStyle(.kodosi(.ghost, size: .small)).accessibilityIdentifier("signIn.open")
                        }
                    }
                } else {
                    ProgressCaption(text: state.message ?? String(localized: "Connecting your account"))
                        .accessibilityLabel(Text("Connecting account"))
                }
            }
            .frame(maxWidth: .infinity, minHeight: 104)
            .transition(.opacity)
            HStack(spacing: 8) {
                Spacer()
                keys
            }
        }
        .padding(24).frame(width: 460)
        .animation(theme.motion.spring, value: state)
    }

    @ContentBuilder
    private var keys: some View {
        if problem != nil {
            Button("Close") { deps.dismissSignIn() }.buttonStyle(.kodosi(.ghost)).accessibilityIdentifier("signIn.cancel")
            if deps.updateRequired, deps.updater.started {
                Button(deps.updater.actionTitle) { deps.updater.restart() }.buttonStyle(.kodosi(.primary))
                    .accessibilityIdentifier("signIn.update")
            } else {
                Button("Try again") { account.restartSignIn() }.buttonStyle(.kodosi(.primary)).accessibilityIdentifier("signIn.retry")
            }
        } else if state.step == .ready {
            Button("Done") { deps.dismissSignIn() }.buttonStyle(.kodosi(.primary)).keyboardShortcut(.defaultAction)
                .accessibilityIdentifier("signIn.done")
        } else if state.isUntrusted {
            Button("Not now") { deps.dismissSignIn() }.buttonStyle(.kodosi(.ghost)).keyboardShortcut(.cancelAction)
                .accessibilityIdentifier("signIn.later")
        } else {
            Button("Cancel") { deps.cancelSignIn() }.buttonStyle(.kodosi(.ghost)).keyboardShortcut(.cancelAction)
                .accessibilityIdentifier("signIn.cancel")
        }
    }
}
