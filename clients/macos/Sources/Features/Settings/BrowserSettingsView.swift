import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct BrowserSettingsView: View {
    private static let clearKey = "clear"
    private static let engineKey = "engine"
    private static let privacyKey = "privacy"

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @AppStorage(BrowserHistory.storageKey) private var history = BrowserHistory()
    @State private var status: BrowserStatus?
    /// Counts the questions about the browser's state. Only the answer to the last one counts.
    @State private var asked = 0
    @State private var attempt = Attempt()
    @State private var done: [String: String] = [:]
    @State private var clearing = false
    @State private var chosen: BrowserPrivacy?

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            ListGroup {
                ListRow(String(localized: "Kodosi Browser"), subtitle: engineLine) {
                    if let status, status.getting == nil {
                        step(status.engine == nil ? String(localized: "Download") : String(localized: "Check for Updates"),
                             key: Self.engineKey, identifier: "settings.browser.get")
                        {
                            try await deps.commands.getBrowser()
                            let fresh = try await deps.commands.browserStatus()
                            if status.engine != nil, status.engine == fresh.engine {
                                done[Self.engineKey] = String(localized: "Up to date")
                            }
                        }
                    }
                }
            }
            ListGroup(footer: "Applies right away without restarting the browser.") {
                privacyChoice(String(localized: "Block ads and trackers"), String(localized: "Uses EasyList and EasyPrivacy filter lists"),
                              isOn: privacy(\.adblock))
                    .accessibilityIdentifier("settings.browser.adblock")
            }
            if let excluded = shownPrivacy?.excludedHosts, !excluded.isEmpty {
                ListGroup(title: "Excluded sites") {
                    ForEach(excluded, id: \.self) { host in
                        ListRow(host) {
                            let token = AccessibilityIdentifier.token(host)
                            Button("Remove") { changePrivacy { $0.excludedHosts.removeAll { $0 == host } } }
                                .buttonStyle(.kodosi(.secondary, size: .small))
                                .disabled(attempt.running)
                                .accessibilityIdentifier("settings.browser.excluded.\(token)")
                        }
                    }
                }
            }
            ListGroup(footer: "Changing these restarts Kodosi Browser and reloads its pages.") {
                privacyChoice(String(localized: "Form predictions from Google"),
                              String(localized: "Sends Google a code for each form to help fill it in"), isOn: privacy(\.formPredictions))
                    .accessibilityIdentifier("settings.browser.formPredictions")
                privacyChoice(String(localized: "Cross-site cookies"),
                              String(localized: "Sites inside a page, like a YouTube video, recognize you"), isOn: privacy(\.crossSiteCookies))
                    .accessibilityIdentifier("settings.browser.crossSiteCookies")
            }
            ListGroup(title: "Copy sign-ins",
                      footer: "Agents in your private sessions on this computer can use copied sign-ins. Passkeys stay in your browser.")
            {
                if let status, status.sources.isEmpty {
                    ListRow(String(localized: "No other browser on this Mac"))
                }
                ForEach(status?.sources ?? [], id: \.self) { source in
                    ListRow(title: source.name,
                            subtitle: source.protected ? String(localized: "Needs Full Disk Access") : done[source.name])
                    {
                        BrowserIcon(browser: source.browser)
                    } trailing: {
                        let token = AccessibilityIdentifier.token(source.name)
                        if source.protected {
                            Button("Allow…") { PrivacyGuide.shared.show(.fullDiskAccess, theme: theme) }
                                .buttonStyle(.kodosi(.secondary, size: .small))
                                .accessibilityIdentifier("settings.browser.allow.\(token)")
                        } else {
                            CopySignIns(source: source.name, copying: attempt.subject == source.name) { scope in
                                run(source.name) {
                                    let sites = try await deps.commands.copySignIns(from: source.name, scope: scope)
                                    done[source.name] = String(localized: "Copied for \(sites) sites")
                                }
                            }
                            .disabled(attempt.running)
                            .accessibilityIdentifier("settings.browser.copy.\(token)")
                        }
                    }
                }
            }
            ListGroup {
                ListRow(String(localized: "Copied sign-ins"), subtitle: copiedLine) {
                    step(String(localized: "Remove"), key: "forget", identifier: "settings.browser.forget", disabled: (status?.sites ?? 0) == 0) {
                        _ = try await deps.commands.removeCopiedSignIns()
                        done = [:]
                    }
                }
                ListRow(String(localized: "Browsing data"),
                        subtitle: done[Self.clearKey] ?? String(localized: "Sign-ins and site data of your private sessions"))
                {
                    Button("Remove All…") { clearing = true }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                        .disabled(attempt.running)
                        .accessibilityIdentifier("settings.browser.clear")
                }
            }
            if let failure = attempt.failure {
                ErrorNote(message: failure).transition(AnyTransition.rise)
            }
        }
        .animation(theme.motion.spring, value: attempt.failure)
        .animation(theme.motion.spring, value: status)
        .confirmationDialog("Remove all browsing data?", isPresented: $clearing, titleVisibility: .visible) {
            Button("Remove All", role: .destructive) { clear() }
        } message: { Text("Sites forget you in your private sessions on this Mac, and open pages reload.") }
        .task(id: deps.accountEpoch) {
            clearing = false
            await look()
        }
        .task(id: getting) {
            while getting {
                try? await Task.sleep(for: .milliseconds(400))
                if !Task.isCancelled { try? await load() }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            if !attempt.running {
                Task { await look() }
            }
        }
    }

    private var getting: Bool {
        attempt.subject == Self.engineKey || status?.getting != nil
    }

    private var engineLine: String {
        guard let status else { return String(localized: "Looking on this Mac") }
        if let getting = status.getting {
            return String(localized: "Downloading, \(getting)%")
        }
        guard let engine = status.engine else { return String(localized: "Downloads when the shared browser first opens") }
        return done[Self.engineKey].map { "\(engine) · \($0)" } ?? engine
    }

    private var copiedLine: String {
        guard let sites = status?.sites, sites > 0 else { return String(localized: "None") }
        return String(localized: "For \(sites) sites")
    }

    private var shownPrivacy: BrowserPrivacy? {
        chosen ?? status?.privacy
    }

    private func privacy(_ choice: WritableKeyPath<BrowserPrivacy, Bool>) -> Binding<Bool> {
        Binding { shownPrivacy?[keyPath: choice] ?? false } set: { on in changePrivacy { $0[keyPath: choice] = on } }
    }

    private func changePrivacy(_ change: (inout BrowserPrivacy) -> Void) {
        guard !attempt.running, var changed = shownPrivacy else { return }
        change(&changed)
        chosen = changed
        run(Self.privacyKey) { [changed] in try await deps.commands.setBrowserPrivacy(changed) }
    }

    private func privacyChoice(_ title: String, _ subtitle: String, isOn: Binding<Bool>) -> some View {
        SwitchRow(title, subtitle: subtitle, isOn: isOn).disabled(shownPrivacy == nil || attempt.running)
    }

    private func step(_ title: String, key: String, identifier: String, disabled: Bool = false,
                      _ action: @escaping @MainActor () async throws -> Void) -> some View
    {
        Button {
            run(key, action)
        } label: {
            BusyLabel(title: title, busy: attempt.subject == key)
        }
        .buttonStyle(.kodosi(.secondary, size: .small))
        .disabled(attempt.running || disabled)
        .accessibilityIdentifier(identifier)
    }

    private func clear() {
        let epoch = deps.accountEpoch
        run(Self.clearKey) {
            guard epoch == deps.accountEpoch else { return }
            let account = deps.account.userId
            try await deps.commands.removeBrowsingData()
            history.removeLocal(account: account)
            done = [Self.clearKey: String(localized: "Removed")]
        }
    }

    private func load() async throws {
        asked += 1
        let mine = asked
        let fresh = try await deps.commands.browserStatus()
        guard !Task.isCancelled, mine == asked else { return }
        status = fresh
        chosen = nil
    }

    private func look() async {
        do { try await load() } catch {
            if !Task.isCancelled { attempt.failure = error.localizedDescription }
        }
    }

    private func run(_ key: String, _ action: @escaping @MainActor () async throws -> Void) {
        done[key] = nil
        attempt.run(key) {
            do { try await action() } catch {
                try? await load()
                throw error
            }
            try await load()
        }
    }
}

private struct BusyLabel: View {
    let title: String
    let busy: Bool

    var body: some View {
        Text(title).opacity(busy ? 0 : 1)
            .overlay {
                if busy { Spinner(size: 12) }
            }
    }
}

private struct CopySignIns: View {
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

private struct BrowserIcon: View {
    private static let apps = [
        "chrome": "com.google.Chrome", "edge": "com.microsoft.edgemac", "brave": "com.brave.Browser",
        "chromium": "org.chromium.Chromium", "arc": "company.thebrowser.Browser", "vivaldi": "com.vivaldi.Vivaldi",
        "firefox": "org.mozilla.firefox", "safari": "com.apple.Safari",
    ]
    private static var icons: [String: NSImage] = [:]

    let browser: String

    var body: some View {
        if let icon = Self.icon(of: browser) {
            Image(nsImage: icon).resizable().interpolation(.high).frame(width: 28, height: 28)
                .accessibilityHidden(true)
        } else {
            IconTile(symbol: .web, tint: TileTint.teal, size: 28)
        }
    }

    private static func icon(of browser: String) -> NSImage? {
        if let icon = icons[browser] {
            return icon
        }
        guard let identifier = apps[browser],
              let app = NSWorkspace.shared.urlForApplication(withBundleIdentifier: identifier) else { return nil }
        let icon = NSWorkspace.shared.icon(forFile: app.path(percentEncoded: false))
        icons[browser] = icon
        return icon
    }
}
