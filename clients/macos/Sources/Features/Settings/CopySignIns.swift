import KodosiBridge
import KodosiDesign
import SwiftUI

/// The key that copies the sign-ins of another browser: of one site, or of all.
struct CopySignIns: View {
    let source: String
    let copying: Bool
    let copy: (SignInScope) -> Void
    @State private var showing = false
    @State private var domain = ""
    @State private var allSites = false

    var body: some View {
        Button {
            domain = ""
            allSites = false
            showing = true
        } label: {
            BusyLabel(title: String(localized: "Copy…"), busy: copying)
        }
        .buttonStyle(.kodosi(.secondary, size: .small))
        .popover(isPresented: $showing) {
            VStack(alignment: .leading, spacing: 12) {
                Text("Copy sign-ins").fontWeight(.semibold)
                Text(source).appTextStyle(.footnote)
                TextField("Exact domain (example.com)", text: $domain)
                    .textFieldStyle(.plain).padding(10).well(Radius.md)
                    .disabled(allSites)
                    .accessibilityIdentifier("settings.browser.domain")
                Text("Copying just mail.example.com excludes sign-ins for example.com.")
                    .appTextStyle(.footnote)
                    .fixedSize(horizontal: false, vertical: true)
                Toggle("All sites", isOn: $allSites)
                    .toggleStyle(.checkbox)
                    .accessibilityIdentifier("settings.browser.allSites")
                Text("Agents in your private sessions on this computer can use copied sign-ins. Passkeys stay in your browser.").appTextStyle(.footnote).fixedSize(horizontal: false, vertical: true)
                HStack {
                    Spacer()
                    Button("Cancel") { showing = false }
                        .buttonStyle(.kodosi(.secondary))
                        .keyboardShortcut(.cancelAction)
                    Button(allSites ? String(localized: "Copy all sites") : String(localized: "Copy")) {
                        showing = false
                        copy(allSites ? .all : .site(domain))
                    }
                    .buttonStyle(.kodosi(.primary))
                    .disabled(!allSites && domain.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("settings.browser.confirmCopy")
                }
            }
            .frame(width: 300)
            .padding(16)
        }
    }
}

/// A key's words, which make room for the wait.
struct BusyLabel: View {
    let title: String
    let busy: Bool

    var body: some View {
        Text(title).opacity(busy ? 0 : 1)
            .overlay {
                if busy { Spinner(size: 12) }
            }
    }
}
