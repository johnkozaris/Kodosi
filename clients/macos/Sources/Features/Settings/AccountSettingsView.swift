import KodosiBridge
import KodosiDesign
import SwiftUI

struct AccountSettingsView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var code = ""
    @FocusState private var codeFocused: Bool
    @State private var removing: MyDeviceEntry?

    private var account: AccountStore {
        deps.account
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            if account.userId == nil {
                SignInView().frame(height: 380)
            } else {
                VStack(alignment: .leading, spacing: 8) {
                    AccountCard()
                    if let kept {
                        Text(kept).appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
                            .padding(.leading, 4).fixedSize(horizontal: false, vertical: true)
                            .accessibilityIdentifier("settings.account.kept")
                    }
                }
                if account.localDeviceEnrolled, let reset = account.otherDeviceReset {
                    StartFreshRequest(reset: reset, stop: account.stopReset)
                        .transition(AnyTransition.rise)
                }
                if !account.localDeviceEnrolled {
                    VStack(spacing: 14) {
                        Text("Trust this Mac").appTextStyle(.headline).foregroundStyle(theme.colors.ink)
                        DeviceTrustChoices(account: account, trust: deps.deviceTrust, device: ThisDevice.name, signInAgain: deps.restartSignIn)
                    }
                    .padding(20).frame(maxWidth: .infinity)
                    .raised(Radius.xl)
                }
                if !account.orderedDevices.isEmpty {
                    devices
                }
                if account.localDeviceEnrolled {
                    addDevice
                    RecoveryKeyCard()
                }
                AccountDeletion(open: deps.openExternalURL)
            }
        }
        .animation(theme.motion.spring, value: account.devices)
        .animation(theme.motion.spring, value: account.deletion)
        .animation(theme.motion.spring, value: account.deviceRequests)
        .animation(theme.motion.spring, value: account.pendingReset)
        .asksBeforeRemoving($removing)
        .asksBeforeApproving()
        .onAppear {
            if account.userId != nil {
                deps.commands.perform("devices.refresh")
            }
            if deps.workbench.focusesDeviceCode {
                codeFocused = true
                deps.workbench.focusesDeviceCode = false
            }
        }
    }

    private var devices: some View {
        let labels = deps.deviceLabels
        return ListGroup(title: "Your devices") {
            ForEach(account.orderedDevices) { device in
                let name = labels.device(device)
                let here = device.deviceId == account.selfDeviceId
                ListRow(name, subtitle: device.recoveryKey ? String(localized: "Approves a new device when you have no other device")
                    : here && name != ThisDevice.title ? ThisDevice.title : nil,
                    symbol: device.recoveryKey ? .key : here ? .computerMac
                        : deps.power.computers[device.deviceId].map { .computer($0.system) } ?? .pair,
                    tint: here ? TileTint.orange : TileTint.graphite)
                {
                    if account.canRemove(device) {
                        IconButton(title: "Remove \(name)?", symbol: .minusCircle, identifier: "settings.devices.remove.\(device.deviceId)",
                                   destructive: true) { removing = device }
                    }
                }
                .truncationMode(.middle)
            }
        }
    }

    private var addDevice: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Add a device").appTextStyle(.subhead).foregroundStyle(theme.colors.inkMuted).padding(.leading, 4)
            if !account.deviceRequests.isEmpty {
                ListGroup {
                    ForEach(account.deviceRequests) { DeviceRequestRow($0) }
                }
                .transition(AnyTransition.rise)
            }
            way(.qr) {
                Text("A new phone scans a code").appTextStyle(.callout).foregroundStyle(theme.colors.ink)
                Spacer()
                Button("Show a code") { account.offerDevice() }
                    .buttonStyle(.kodosi(.secondary))
                    .accessibilityIdentifier("settings.devices.offer")
            }
            way(.pair) {
                TextField("Code shown on the other device", text: Binding(get: { code }, set: { code = DeviceCode.format($0) }))
                    .textFieldStyle(.plain).appTextStyle(.callout).onSubmit(approve)
                    .focused($codeFocused)
                    .accessibilityIdentifier("settings.devices.code")
                Button("Approve", action: approve)
                    .buttonStyle(.kodosi(.primary))
                    .disabled(!DeviceCode.isComplete(code))
                    .accessibilityIdentifier("settings.devices.approve")
            }
            .disabled(account.approval?.isBusy == true)
            .onChange(of: account.deviceToConfirm) { _, label in
                if label != nil {
                    code = ""
                }
            }
            if case let .failed(message) = account.approval {
                ErrorNote(message: message)
                    .accessibilityIdentifier("settings.devices.approvalError")
            }
        }
    }

    private func way(_ symbol: KodosiIcon, @ContentBuilder content: () -> some View) -> some View {
        HStack(spacing: 8) {
            Image(icon: symbol).font(scaled: 13, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
            content()
        }
        .padding(.leading, 16).padding(.trailing, 6).frame(height: 46)
        .raisedCapsule()
    }

    private var kept: String? {
        switch account.credentialStore {
        case "keychain": String(localized: "Kodosi keeps your sign-in in the Keychain.")
        case "privateFile": account.credentialFolder.map { String(localized: "Kodosi keeps your sign-in in private files in \($0).") }
        default: nil
        }
    }

    private func approve() {
        guard DeviceCode.isComplete(code) else { return }
        account.checkDevice(code: code)
    }
}
