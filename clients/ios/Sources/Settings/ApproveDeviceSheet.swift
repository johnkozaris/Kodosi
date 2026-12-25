import KodosiBridge
import KodosiDesign
import SwiftUI

struct ApproveDeviceSheet: View {
    @Environment(AccountStore.self) private var account
    @Environment(\.theme) private var theme
    @Environment(\.dismiss) private var dismiss
    @State private var code = ""
    @State private var scanning = false
    @FocusState private var codeFocused: Bool

    private var approving: Bool {
        account.approval?.isBusy == true
    }

    var body: some View {
        Group {
            if case let .approved(label) = account.approval {
                DeviceApproved(label, identifier: "settings.approve") { dismiss() }.padding(.top, 24)
            } else if scanning {
                scanner
            } else {
                form
            }
        }
        .animation(theme.motion.spring, value: account.approval)
        .animation(theme.motion.spring, value: scanning)
        .sheetPage(Text("Add a device"), width: 460, leave: .close("settings.approve.close"))
        .sensoryFeedback(trigger: account.approval) { _, approval in
            switch approval {
            case .approved: .success
            case .failed: .error
            case .checking, .confirming, .approving, nil: nil
            }
        }
        .asksBeforeApproving()
        .onDisappear { account.finishApproval() }
    }

    private var form: some View {
        VStack(spacing: 24) {
            VStack(spacing: 12) {
                IconTile(symbol: .pair, size: 58)
                    .arrive()
                Text("On the new device, choose Approve from another device. Then scan the code that it shows, or enter it.")
                    .appTextStyle(.callout)
                    .foregroundStyle(theme.colors.inkMuted)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .arrive(delay: 0.04)
            }
            if !account.deviceRequests.isEmpty {
                ListGroup {
                    ForEach(account.deviceRequests) { DeviceRequestRow($0) }
                }
                .transition(AnyTransition.rise)
            }
            Button { scanning = true } label: {
                Label("Scan the code", icon: .scan)
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.kodosi(.primary, size: .large))
            .disabled(approving)
            .accessibilityIdentifier("settings.approve.scan")
            .arrive(delay: 0.08)
            codeField
                .arrive(delay: 0.12)
            if case let .failed(message) = account.approval {
                ErrorNote(message: message)
                    .accessibilityIdentifier("settings.approve.error")
                    .transition(AnyTransition.rise)
            }
            Button(action: approve) {
                Text(approving ? "Approving" : "Approve")
                    .shimmer(approving)
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.kodosi(.secondary, size: .large))
            .disabled(!DeviceCode.isComplete(code) || approving)
            .accessibilityIdentifier("settings.devices.approve")
            .arrive(delay: 0.16)
        }
    }

    /// Closing a nested sheet just as a scan finishes can suppress the approval dialog.
    private var scanner: some View {
        VStack(spacing: 16) {
            CodeScanView(scan: CodeScan(
                hint: "Point the camera at the code that the new device shows.", other: "This is not the code of a new device.",
                identifier: "settings.approve.scan", accepts: { DeviceCode.scanned(in: $0, for: .approve) },
                found: { scanned in
                    scanning = false
                    account.checkDevice(code: scanned)
                },
            ))
            .frame(height: 440)
            Button { scanning = false } label: { Text("Enter the code") }
                .buttonStyle(.kodosi(.ghost))
                .accessibilityIdentifier("settings.approve.enter")
        }
    }

    private var codeField: some View {
        TextField(
            String(localized: "Code shown on the other device"), text: $code, prompt: Text(verbatim: "XXXX-XXXX-XXXX"),
        )
        .onChange(of: code) { _, typed in
            code = DeviceCode.format(typed)
            // The error was about the code that stood here before.
            if case .failed = account.approval { account.finishApproval() }
        }
        .font(.system(.title2, design: .monospaced, weight: .semibold))
        .multilineTextAlignment(.center)
        .textInputAutocapitalization(.characters)
        .autocorrectionDisabled()
        .keyboardType(.asciiCapable)
        .submitLabel(.done)
        .onSubmit(approve)
        .focused($codeFocused)
        .disabled(approving)
        .textFieldStyle(.plain)
        .tint(theme.colors.accent)
        .foregroundStyle(theme.colors.ink)
        .padding(.horizontal, 18)
        .frame(minHeight: 60)
        .well(Radius.xl)
        .overlay {
            RoundedRectangle(cornerRadius: Radius.xl, style: .continuous)
                .strokeBorder(theme.colors.accent.opacity(codeFocused ? 0.55 : 0), lineWidth: 1.5)
        }
        .animation(theme.motion.hover, value: codeFocused)
        .accessibilityIdentifier("settings.devices.code")
    }

    private func approve() {
        guard DeviceCode.isComplete(code), !approving else { return }
        codeFocused = false
        account.checkDevice(code: code)
    }
}
