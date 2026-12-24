import KodosiBridge
import KodosiDesign
import KodosiTerminalSessions
import SwiftUI

/// What stands in place of a session that cannot show now, and the keys that help.
public struct SessionCover: Equatable {
    enum Key {
        case connect, reconnect, retry, wake, waking, settings, devices
    }

    let symbol: KodosiIcon?
    let title: String
    var message: String?
    var working = false
    var keys: [Key] = []
    let state: String

    static var connecting: SessionCover {
        SessionCover(symbol: nil, title: String(localized: "Connecting"), working: true, state: "connecting")
    }

    public static func unavailable(_ message: String?) -> SessionCover {
        SessionCover(symbol: .boltOff, title: String(localized: "This session is not available"),
                     message: message ?? String(localized: "The session closed."), keys: [.retry], state: "failed")
    }

    /// `opening` holds while this device asks for the session, and `failure` says why that did not work.
    @MainActor
    public static func of(
        _ session: RuntimeSession, in app: AppCore, opening: Bool = false, failure: String? = nil, render: LiveTerminal.State? = nil,
    ) -> SessionCover? {
        let unreachable = session.unreachable(online: app.account.online)
        let power = session.hostDeviceId.flatMap { app.power.computers[$0] }
        switch session.connectionState {
        case .blocked:
            return SessionCover(symbol: .lock, title: session.statusLabel, message: session.message, keys: [.devices], state: "blocked")
        case .connecting where unreachable, .offline where unreachable:
            return SessionCover(symbol: .offline, title: String(localized: "Offline"),
                                message: String(localized: "The session opens when the connection is back."), keys: [.reconnect],
                                state: "unreachable")
        case .offline where session.status == .offline:
            let waking = power?.busy == .waking
            let wake: [Key] = waking ? [.waking] : power?.canWake == true ? [.wake] : []
            return SessionCover(symbol: .offline, title: session.statusLabel,
                                message: power?.problem ?? String(localized: "The session opens when its computer is back."),
                                working: waking, keys: (power?.checkLocalNetwork == true ? [.settings] : []) + wake, state: "away")
        case .offline where !opening:
            return SessionCover(symbol: .offline, title: session.statusLabel, message: failure ?? session.message,
                                keys: session.canOpen ? [.connect] : [], state: "offline")
        case .local, .connected:
            switch render {
            case .rendered: return nil
            case let .closed(message): return unavailable(message)
            case let .failed(message): return unavailable(message)
            case .connecting, nil: return connecting
            }
        case .connecting, .offline:
            return connecting
        }
    }
}

public struct SessionCoverCard: View {
    @Environment(AccountStore.self) private var account
    @Environment(PowerStore.self) private var power
    @Environment(\.theme) private var theme
    private let cover: SessionCover
    private let session: RuntimeSession
    private let identifier: String
    private let connect: () -> Void
    private let retry: () -> Void
    private let openSettings: (() -> Void)?
    private let openDevices: (() -> Void)?

    /// A key without an action on this device does not show.
    public init(
        _ cover: SessionCover, of session: RuntimeSession, identifier: String, connect: @escaping () -> Void, retry: @escaping () -> Void,
        openSettings: (() -> Void)? = nil, openDevices: (() -> Void)? = nil,
    ) {
        self.cover = cover
        self.session = session
        self.identifier = identifier
        self.connect = connect
        self.retry = retry
        self.openSettings = openSettings
        self.openDevices = openDevices
    }

    public var body: some View {
        SessionStateCard(symbol: cover.symbol, title: cover.title, message: cover.message, working: cover.working) {
            ForEach(cover.keys, id: \.self, content: key)
        }
        .background(theme.colors.terminal)
        .accessibilityIdentifier("\(identifier).state.\(cover.state)")
    }

    @ContentBuilder private func key(_ key: SessionCover.Key) -> some View {
        switch key {
        case .wake, .waking:
            Button(key == .wake ? "Wake" : "Waking…") { session.hostDeviceId.map(power.wake) }
                .buttonStyle(.kodosi(.primary)).disabled(key == .waking)
                .accessibilityIdentifier("\(identifier).wake")
        case .connect:
            Button("Connect", action: connect).buttonStyle(.kodosi(.primary)).accessibilityIdentifier("\(identifier).connect")
        case .reconnect:
            Button("Try again") { account.retryConnection() }.buttonStyle(.kodosi(.primary))
                .accessibilityIdentifier("\(identifier).unreachable.retry")
        case .retry:
            Button("Try again", action: retry).buttonStyle(.kodosi(.primary)).accessibilityIdentifier("\(identifier).retry")
        case .settings:
            if let openSettings {
                Button("Open System Settings", action: openSettings).accessibilityIdentifier("\(identifier).localNetwork")
            }
        case .devices:
            if let openDevices { Button("Open devices", action: openDevices) }
        }
    }
}
