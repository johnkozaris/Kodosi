import KodosiBridge
import KodosiDesign
import SwiftUI

/// The accounts of an agent, and the form for one more.
struct AccountMenu: View {
    @Environment(\.theme) private var theme
    let info: AgentInfo
    let plan: LaunchPlan
    let launcher: LauncherState
    let close: () -> Void
    let pick: (String) -> Void
    @State private var adding = false

    var body: some View {
        if adding {
            NewAccountForm(info: info, launcher: launcher, added: close)
        } else {
            PickerList(
                rows: PickerRow.accounts(of: info, plan: plan, pick: pick) + (info.addsAccounts ? [PickerRow(
                    id: "menu.add", title: String(localized: "Add an account"),
                    subtitle: String(localized: "Another subscription with its own sign-in"), icon: .slot(.add), adds: true,
                ) {
                    withAnimation(theme.motion.snappy) { adding = true }
                }] : []),
                identifier: "launcher.list.account", width: 330, close: close,
            )
        }
    }
}

private struct NewAccountForm: View {
    @Environment(\.theme) private var theme
    let info: AgentInfo
    let launcher: LauncherState
    let added: () -> Void
    @State private var name = ""
    @State private var attempt = Attempt()
    @FocusState private var focused: Bool

    private var slug: String {
        name.trimmingCharacters(in: .whitespaces).lowercased().split(separator: " ").joined(separator: "-")
    }

    var body: some View {
        let folder = info.accounts.first?.folder ?? "~/.\(info.program)"
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                AccountMark(initial: slug.isEmpty ? "+" : String(slug.prefix(1)), key: "\(folder)-\(slug)", signedIn: false, size: 30)
                    .animation(theme.motion.snappy, value: slug.prefix(1))
                TextField("Name", text: $name, prompt: Text("work, personal…"))
                    .focused($focused)
                    .onSubmit(submit)
                    .shimmer(attempt.running)
                    .accessibilityLabel(Text("Account name"))
                    .accessibilityIdentifier("launcher.account.name")
                Button("Add", action: submit)
                    .buttonStyle(.kodosi(.primary))
                    .disabled(slug.isEmpty || attempt.running)
                    .accessibilityIdentifier("launcher.account.add")
            }
            Text(verbatim: slug.isEmpty ? String(localized: "\(info.kind.label) asks you to sign in the first time.") : "\(folder)-\(slug)")
                .appTextStyle(slug.isEmpty ? .footnote : .monoCaption)
                .foregroundStyle(theme.colors.inkFaint)
                .padding(.leading, 40)
                .contentTransition(.interpolate)
                .animation(theme.motion.snappy, value: slug)
            if let failure = attempt.failure {
                Text(verbatim: failure).appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 40)
                    .transition(.opacity)
            }
        }
        .padding(14)
        .frame(width: 340)
        .textFieldStyle(WellTextFieldStyle())
        .animation(theme.motion.fade, value: attempt.failure)
        .onAppear { focused = true }
    }

    private func submit() {
        guard !slug.isEmpty else { return }
        attempt.run {
            try await launcher.addAccount(info.agent, name: name)
            added()
        }
    }
}
