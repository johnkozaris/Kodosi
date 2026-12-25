import Combine
import notify
import SwiftUI
import UIKit
import UserNotifications

final class ShareController: UIViewController {
    override func viewDidLoad() {
        super.viewDidLoad()
        guard let extensionContext else { return }
        let host = UIHostingController(rootView: ShareReceipt(context: extensionContext))
        addChild(host)
        host.view.frame = view.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(host.view)
        host.didMove(toParent: self)
    }
}

private struct ShareReceipt: View {
    @Environment(\.colorScheme) private var colorScheme
    let context: NSExtensionContext
    @State private var saved: ShareInbox.Item?
    @State private var failure: ShareInbox.Failure?
    @State private var finished = false
    @State private var reminder: Task<Void, Never>?

    var body: some View {
        ScrollView {
            VStack(spacing: 20) {
                if let saved {
                    Image(systemName: "tray.and.arrow.down.fill")
                        .font(.largeTitle).foregroundStyle(.tint)
                        .accessibilityHidden(true)
                    VStack(spacing: 6) {
                        Text("Saved in Kodosi", tableName: "Share")
                            .font(.title2.weight(.semibold))
                            .accessibilityAddTraits(.isHeader)
                        Text(verbatim: saved.names.isEmpty ? saved.text : saved.names.formatted())
                            .foregroundStyle(.secondary).lineLimit(3)
                    }
                    Text("Open Kodosi to choose where to send or paste.", tableName: "Share")
                        .accessibilityIdentifier("share.saved")
                } else if let failure {
                    Text(verbatim: failure.localizedDescription).accessibilityIdentifier("share.error")
                } else {
                    ProgressView { Text("Saving…", tableName: "Share") }
                }
                if saved != nil || failure != nil {
                    Button(action: finish) {
                        Text("Done", tableName: "Share").fontWeight(.semibold)
                            .foregroundStyle(colorScheme == .dark ? Color.black : Color.white)
                            .frame(maxWidth: .infinity, minHeight: 32)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.large)
                    .accessibilityIdentifier("share.done")
                } else {
                    Button(role: .cancel, action: finish)
                }
            }
            .multilineTextAlignment(.center)
            .frame(maxWidth: 400)
            .padding(28)
            .frame(maxWidth: .infinity)
        }
        .defaultScrollAnchor(.center, for: .alignment)
        .scrollBounceBehavior(.basedOnSize)
        .tint(colorScheme == .dark ? Color(red: 0.92, green: 0.64, blue: 0.49) : Color(red: 0.60, green: 0.27, blue: 0.09))
        .sensoryFeedback(.success, trigger: saved?.id)
        .task { await capture() }
        .onReceive(NotificationCenter.default.publisher(for: .NSExtensionHostDidEnterBackground)) { _ in
            if saved != nil { finish() }
        }
    }

    private func finish() {
        guard !finished else { return }
        finished = true
        if saved != nil {
            Task {
                await reminder?.value
                context.completeRequest(returningItems: nil)
            }
        } else {
            context.cancelRequest(withError: failure ?? CocoaError(.userCancelled))
        }
    }

    private func capture() async {
        guard !finished, saved == nil, failure == nil else { return }
        do {
            guard let inbox = ShareInbox.shared, let owner = try inbox.owner() else { throw ShareInbox.Failure.signedOut }
            var item = try inbox.begin(for: owner)
            do {
                item = try await ShareInput.read(context.inputItems, into: item, inbox: inbox)
                guard !finished, !Task.isCancelled else { throw CancellationError() }
                try inbox.publish(item, for: owner)
            } catch {
                try? inbox.remove(item)
                throw error
            }
            notify_post(ShareInbox.reminder)
            if owner.reminders == true {
                let content = UNMutableNotificationContent()
                content.body = String(localized: "Open Kodosi to choose where to send or paste.", table: "Share")
                let request = UNNotificationRequest(identifier: ShareInbox.reminder, content: content, trigger: nil)
                reminder = Task { try? await UNUserNotificationCenter.current().add(request) }
            }
            saved = item
        } catch {
            failure = error as? ShareInbox.Failure ?? .unreadable
        }
    }
}
