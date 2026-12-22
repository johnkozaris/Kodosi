import KodosiBridge
import KodosiDesign
import SwiftUI

struct NewAccountForm: View {
    @Environment(\.theme) private var theme
    let agent: String
    let folder: String
    let error: String?
    let saving: Bool
    let add: (String) -> Void
    @State private var name = ""
    @FocusState private var focused: Bool

    private var slug: String {
        name.trimmingCharacters(in: .whitespaces).lowercased().split(separator: " ").joined(separator: "-")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                AccountMark(initial: slug.isEmpty ? "+" : String(slug.prefix(1)), key: "\(folder)-\(slug)", signedIn: false, size: 30)
                    .animation(theme.motion.snappy, value: slug.prefix(1))
                TextField("Name", text: $name, prompt: Text("work, personal…"))
                    .focused($focused)
                    .onSubmit(submit)
                    .shimmer(saving)
                    .accessibilityLabel(Text("Account name"))
                    .accessibilityIdentifier("launcher.account.name")
                Button("Add", action: submit)
                    .buttonStyle(.kodosi(.primary))
                    .disabled(slug.isEmpty || saving)
                    .accessibilityIdentifier("launcher.account.add")
            }
            Text(verbatim: slug.isEmpty ? String(localized: "\(agent) asks you to sign in the first time.") : "\(folder)-\(slug)")
                .appTextStyle(slug.isEmpty ? .footnote : .monoCaption)
                .foregroundStyle(theme.colors.inkFaint)
                .padding(.leading, 40)
                .contentTransition(.interpolate)
                .animation(theme.motion.snappy, value: slug)
            if let error {
                Text(verbatim: error).appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 40)
                    .transition(.opacity)
            }
        }
        .padding(14)
        .frame(width: 340)
        .textFieldStyle(WellTextFieldStyle())
        .onAppear { focused = true }
    }

    private func submit() {
        guard !slug.isEmpty, !saving else { return }
        add(name)
    }
}
