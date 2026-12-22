import KodosiBridge
import KodosiDesign
import SwiftUI

struct DevicesSection: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @State private var approving = false

    private var account: AccountStore {
        model.account
    }

    var body: some View {
        if account.localDeviceEnrolled, let reset = account.otherDeviceReset {
            StartFreshRequest(reset: reset, stop: account.stopReset)
        }
        if !account.orderedDevices.isEmpty {
            ListGroup(title: "Your devices") {
                ForEach(account.orderedDevices) { device in
                    DeviceRow(device: device)
                }
            }
        }
        if account.localDeviceEnrolled {
            ListGroup {
                ForEach(account.deviceRequests) { request in
                    Button { approving = true } label: { DeviceRequestRow(request) }
                        .buttonStyle(ListRowButtonStyle())
                        .accessibilityIdentifier("settings.devices.request.\(request.requestId)")
                }
                Button { approving = true } label: {
                    ListRow(String(localized: "Add a device"), subtitle: String(localized: "Scan or type the code on the new device"),
                            symbol: .pair, tint: theme.colors.accent)
                    {
                        Disclosure()
                    }
                }
                .buttonStyle(ListRowButtonStyle())
                .accessibilityIdentifier("settings.devices.add")
            }
            .sheet(isPresented: $approving) {
                ApproveDeviceSheet()
            }
        }
    }
}

struct DeviceRow: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @State private var removing: MyDeviceEntry?
    let device: MyDeviceEntry

    private var account: AccountStore {
        model.account
    }

    private var isThisDevice: Bool {
        device.deviceId == account.selfDeviceId
    }

    private var removable: Bool {
        account.canRemove(device)
    }

    private var power: ComputerPower? {
        model.power.computers[device.deviceId]
    }

    private var addedAt: Date {
        Date(timeIntervalSince1970: TimeInterval(device.certIssuedAtMs) / 1000)
    }

    private var subtitle: String {
        if device.recoveryKey {
            return String(localized: "Approves a new device when you have no other device")
        }
        if isThisDevice {
            return ThisDevice.title
        }
        return power?.kind
            ?? String(localized: "Added \(addedAt, format: .dateTime.day().month().year())")
    }

    var body: some View {
        let name = model.deviceLabels.device(device)
        if let power, !isThisDevice {
            NavigationLink(value: ComputerRoute(deviceId: device.deviceId)) {
                ListRow(name, subtitle: subtitle, symbol: .computer(power.system), tint: TileTint.graphite) {
                    if let busy = power.busy {
                        Text(verbatim: busy.label).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                            .accessibilityIdentifier("settings.devices.busy.\(device.deviceId)")
                    }
                    Disclosure()
                }
                .wholeSubtitle()
            }
            .buttonStyle(ListRowButtonStyle())
            .accessibilityIdentifier("settings.devices.open.\(device.deviceId)")
        } else {
            ListRow(name, subtitle: subtitle, symbol: device.recoveryKey ? .key : isThisDevice ? .phone : .pair,
                    tint: isThisDevice ? TileTint.orange : TileTint.graphite)
            {
                if removable {
                    Button("Remove…") { removing = device }
                        .buttonStyle(.kodosi(.ghost, size: .small))
                        .accessibilityLabel(Text("Remove \(name)"))
                        .accessibilityIdentifier("settings.devices.remove.\(device.deviceId)")
                }
            }
            .wholeSubtitle()
            .contextMenu {
                if removable {
                    Button(role: .destructive) { removing = device } label: {
                        Label("Remove…", icon: .minusCircle)
                    }
                }
            }
            .asksBeforeRemoving($removing)
        }
    }
}
