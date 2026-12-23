import KodosiBridge
import KodosiDesign
import SwiftUI

public extension View {
    /// Asks before the device with the code that the person entered or scanned gets in.
    func asksBeforeApproving() -> some View {
        modifier(ApprovalQuestion())
    }

    /// Asks before a device loses its access.
    func asksBeforeRemoving(_ device: Binding<MyDeviceEntry?>) -> some View {
        modifier(RemovalQuestion(device: device))
    }
}

private struct ApprovalQuestion: ViewModifier {
    @Environment(AppCore.self) private var app

    /// A name that another device has too says nothing, so the code tells which one it is.
    private var title: Text {
        let name = app.account.deviceToConfirm ?? ""
        return app.deviceLabels.needsCodeContext(name) ? Text("Approve \(name) using the code you entered?") : Text("Approve \(name)?")
    }

    func body(content: Content) -> some View {
        let account = app.account
        content.confirmationDialog(title, isPresented: Binding { account.deviceToConfirm != nil } set: { _ in }, titleVisibility: .visible) {
            Button("Approve") { account.confirmApproval() }
                .accessibilityIdentifier("settings.devices.confirmApprove")
            Button("Cancel", role: .cancel) { account.finishApproval() }
        } message: {
            Text("It gets all your sessions, projects and friends. Approve it only if you have that device with you.")
        }
    }
}

private struct RemovalQuestion: ViewModifier {
    @Environment(AppCore.self) private var app
    @Binding var device: MyDeviceEntry?

    func body(content: Content) -> some View {
        content.confirmationDialog("Remove \(device.map(app.deviceLabels.device) ?? "")?", item: $device, titleVisibility: .visible) { device in
            Button("Remove", role: .destructive) { app.account.revokeDevice(device) }
                .accessibilityIdentifier("settings.devices.confirmRemove")
        } message: { device in
            Text(device.removalMessage(hasRecoveryKey: app.account.hasRecoveryKey))
        }
    }
}

/// A device that waits until the person approves it.
public struct DeviceRequestRow: View {
    @Environment(AppCore.self) private var app
    let request: DeviceLinkRequest

    public init(_ request: DeviceLinkRequest) {
        self.request = request
    }

    public var body: some View {
        ListRow(app.deviceLabels.request(request), subtitle: String(localized: "Waiting for approval"), symbol: .pair, tint: TileTint.graphite) {
            StatusSign(form: .hand)
        }
        .truncationMode(.middle)
    }
}

public struct DeviceApproved: View {
    @Environment(\.theme) private var theme
    let label: String
    let identifier: String
    let done: () -> Void

    public init(_ label: String, identifier: String, done: @escaping () -> Void) {
        self.label = label
        self.identifier = identifier
        self.done = done
    }

    public var body: some View {
        VStack(spacing: 22) {
            StatusSign(form: .done, size: 46)
                .frame(width: 84, height: 84)
                .background(theme.colors.readySoft, in: Circle())
                .transition(AnyTransition.pop)
            VStack(spacing: 8) {
                Text(label.isEmpty ? String(localized: "The device is approved.") : String(localized: "\(label) is approved."))
                    .appTextStyle(.title).foregroundStyle(theme.colors.ink)
                    .accessibilityIdentifier("\(identifier).approved")
                Text("It can use your sessions and projects now.")
                    .appTextStyle(.callout).foregroundStyle(theme.colors.inkMuted)
            }
            .multilineTextAlignment(.center)
            .arrive(delay: 0.1)
            Button(action: done) {
                Text("Done").frame(maxWidth: .infinity)
            }
            .buttonStyle(.kodosi(.primary, size: .large)).keyboardShortcut(.defaultAction)
            .accessibilityIdentifier("\(identifier).done")
            .arrive(delay: 0.18)
        }
    }
}
