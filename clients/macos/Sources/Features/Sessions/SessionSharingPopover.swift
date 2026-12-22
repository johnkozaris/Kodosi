import KodosiBridge
import KodosiDesign
import SwiftUI

struct SessionSharingPopover: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.closePanel) private var dismiss
    let sessionId: String

    var body: some View {
        let current = deps.session(sessionId)
        Group {
            if let current { content(current) }
        }
        .padding(20)
        .popoverSheet(width: 360)
        .onChange(of: deps.accountEpoch) { _, _ in dismiss() }
        .onChange(of: current?.id, initial: true) { if current == nil { dismiss() } }
    }

    private func content(_ session: RuntimeSession) -> some View {
        VStack(alignment: .leading, spacing: 18) {
            HStack(spacing: 11) {
                AgentMark(session: session, size: 34)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Share \(session.name)").appTextStyle(.headline).foregroundStyle(theme.colors.ink).lineLimit(1)
                    Label("Encrypted end to end", icon: .lock.fill).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                }
                Spacer()
                IconButton(title: "Close", symbol: .close, identifier: "sharing.close") { dismiss() }
            }
            let here = deps.viewers(of: session)
            if !here.isEmpty {
                HStack(spacing: 8) {
                    AvatarStack(people: here, size: 22, ring: theme.colors.raised)
                    Text("Here now").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
            }
            if !deps.account.isReady {
                Button(deps.signInPrompt ?? String(localized: "Sign in")) {
                    dismiss()
                    deps.beginSignIn()
                }.buttonStyle(.kodosi(.primary)).frame(maxWidth: .infinity).disabled(deps.account.signingIn)
            } else if session.isOwner {
                SessionSharingEditor(session, current: deps.session, projects: deps.projects, people: deps.people, addFriend: {
                    dismiss()
                    deps.workbench.section = .people
                }, dismiss: { dismiss() })
            }
        }
    }
}
