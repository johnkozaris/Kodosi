import AppKit
import AVFAudio
import KodosiBridge
import KodosiDesign
import SwiftUI
import UserNotifications

/// What this Mac shows to your other devices, where its command is, and what macOS lets Kodosi do.
struct ThisMacSettings: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var notifications: UNAuthorizationStatus?
    @State private var microphone: AVAudioApplication.recordPermission?
    @State private var accessibility: Bool?
    @State private var screenRecording: Bool?
    @State private var revision = 0
    @State private var asking = false
    @State private var screen = ScreenSharingChoice()

    private var commandNote: String {
        guard let link = CommandLineTool.linked else {
            return String(localized: "Agents in Kodosi terminals can always use the kodosi command.")
        }
        if !deps.launcher.findsKodosi {
            return String(localized: "To use kodosi in other terminals, add \((link as NSString).deletingLastPathComponent) to your PATH.")
        }
        return String(localized: "Agents can use the kodosi command in any terminal.")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            VStack(alignment: .leading, spacing: 8) {
                ListGroup(title: "This Mac") {
                    ScreenSharingRow(choice: screen, recording: screenRecording, control: accessibility)
                    ListRow(String(localized: "Command line"), subtitle: commandNote, symbol: .prompt, tint: TileTint.graphite) {
                        Text(CommandLineTool.linked ?? String(localized: "Only in Kodosi terminals"))
                            .appTextStyle(CommandLineTool.linked == nil ? .footnote : .monoCaption).foregroundStyle(theme.colors.inkMuted)
                            .lineLimit(1).truncationMode(.middle).textSelection(.enabled)
                    }
                    .wholeSubtitle()
                }
                if let problem = screen.problem {
                    ErrorNote(message: problem)
                }
            }
            permissions
        }
        .disabled(asking)
        .task(id: revision) {
            async let sharing: Void = screen.refresh(from: deps.commands)
            await refresh()
            await sharing
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            revision += 1
        }
    }

    private var permissions: some View {
        ListGroup(title: "Permissions (macOS)", footer: "Programs in your terminals have the permissions that you give Kodosi.") {
            ListRow(String(localized: "Full Disk Access"), subtitle: String(localized: "Lets Kodosi copy sign-ins from Safari and other browsers"), symbol: .lock, tint: TileTint.amber) {
                Button("Open System Settings") { PrivacyGuide.shared.show(.fullDiskAccess, theme: theme) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("settings.permissions.fullDiskAccess")
            }
            .wholeSubtitle()
            GrantRow(pane: .accessibility, title: Self.deviceControl,
                     use: String(localized: "Lets Kodosi and programs in your terminals control this Mac"),
                     identifier: "settings.permissions.accessibility", granted: accessibility)
            GrantRow(pane: .screenRecording, title: String(localized: "Screen & System Audio Recording"),
                     use: String(localized: "Lets Kodosi and programs in your terminals see the screen"),
                     identifier: "settings.permissions.screenRecording", granted: screenRecording)
            ListRow(String(localized: "App Management"), subtitle: String(localized: "Lets programs in your terminals change other apps"), symbol: .grid, tint: TileTint.purple) {
                Button("Open System Settings") { PrivacyGuide.shared.show(.appManagement, theme: theme) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("settings.permissions.appManagement")
            }
            .wholeSubtitle()
            ListRow(String(localized: "Microphone"), subtitle: microphoneLine, symbol: .mic, tint: TileTint.teal) {
                switch microphone {
                case .undetermined:
                    Button("Allow") {
                        request { _ = await AVAudioApplication.requestRecordPermission() }
                    }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("settings.permissions.microphone")
                case .denied:
                    Button("Open System Settings") { Privacy.open(.microphone) }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                        .accessibilityIdentifier("settings.permissions.microphone")
                default:
                    EmptyView()
                }
            }
            .wholeSubtitle()
            ListRow(String(localized: "Local Network"), subtitle: String(localized: "Lets Kodosi reach and wake your other computers on this network"), symbol: .machines, tint: TileTint.blue) {
                Button("Open System Settings") { Privacy.open(.localNetwork) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("settings.permissions.localNetwork")
            }
            .wholeSubtitle()
            ListRow(String(localized: "Notifications"), subtitle: notificationsLine, symbol: .bell, tint: TileTint.orange) {
                switch notifications {
                case .notDetermined:
                    Button("Allow") {
                        request { _ = try await deps.sessionNotifications.requestAuthorization() }
                    }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("settings.permissions.notifications")
                case .denied:
                    Button("Open System Settings") { Privacy.openNotifications() }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                        .accessibilityIdentifier("settings.permissions.notifications")
                default:
                    EmptyView()
                }
            }
            .wholeSubtitle()
        }
    }

    static var deviceControl: String {
        if #available(macOS 27, *) {
            String(localized: "Device Control and Data Access")
        } else {
            String(localized: "Accessibility")
        }
    }

    private var notificationsLine: String? {
        switch notifications {
        case .authorized, .provisional, .ephemeral: String(localized: "On")
        case .notDetermined: String(localized: "When an agent needs you, finishes or fails")
        case .denied: String(localized: "Off")
        default: nil
        }
    }

    private var microphoneLine: String? {
        switch microphone {
        case .granted: String(localized: "On")
        case .denied: String(localized: "Off")
        case .undetermined: String(localized: "Lets you talk in chats and record meetings")
        default: nil
        }
    }

    private func request(_ ask: @escaping @MainActor () async throws -> Void) {
        guard !asking else { return }
        asking = true
        Task {
            do {
                try await ask()
            } catch {
                deps.commands.report(error)
            }
            asking = false
            revision += 1
        }
    }

    private func refresh() async {
        accessibility = Privacy.accessibility
        microphone = AVAudioApplication.shared.recordPermission
        async let recording = Privacy.freshScreenRecording()
        let status = await deps.sessionNotifications.authorizationStatus()
        guard !Task.isCancelled else { return }
        notifications = status
        let granted = await recording
        guard !Task.isCancelled else { return }
        screenRecording = granted
    }
}

private struct GrantRow: View {
    @Environment(\.theme) private var theme
    let pane: Privacy.Pane
    let title: String
    let use: String
    let identifier: String
    let granted: Bool?

    var body: some View {
        ListRow(title, subtitle: granted == true ? String(localized: "On") : use,
                symbol: pane == .accessibility ? .hand : .recording, tint: TileTint.blue)
        {
            if granted == false {
                Button("Allow…") { PrivacyGuide.shared.show(pane, theme: theme) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier(identifier)
            }
        }
        .wholeSubtitle()
    }
}
