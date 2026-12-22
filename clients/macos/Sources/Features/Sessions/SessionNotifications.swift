import Foundation
import KodosiBridge
import os
@preconcurrency import UserNotifications

final class SessionNotifications {
    enum Cue: String {
        case sound, banner, list
    }

    nonisolated static let terminalKey = "terminal"

    private let driver: any DesktopNotificationDriving
    private var lifetime = UUID().uuidString
    private var incarnations: [String: String] = [:]
    private var pending: Set<String> = []
    private var issued: Set<String> = []
    private var alerts: Set<String> = []
    private var accountEpoch: UInt64 = 0
    private var activated = false
    private var authorization: Task<Bool, any Error>?

    init(driver: any DesktopNotificationDriving = SystemNotificationDriver()) {
        self.driver = driver
    }

    func reconcile(sessions: [RuntimeSession], accountEpoch: UInt64) {
        if self.accountEpoch != accountEpoch {
            clear()
            self.accountEpoch = accountEpoch
        }
        incarnations = Dictionary(uniqueKeysWithValues: sessions.lazy.map { ($0.id, $0.incarnationId) })
        guard !issued.isEmpty else { return }
        let live = Set(sessions.map(identifier))
        let obsolete = issued.subtracting(live)
        issued.subtract(obsolete)
        alerts.subtract(obsolete)
        if !obsolete.isEmpty {
            driver.remove(identifiers: Array(obsolete))
        }
    }

    func activate() {
        guard !activated else { return }
        activated = true
        Task { [weak self, driver] in
            let identifiers = await driver.identifiers()
            guard let self else { return }
            let obsolete = identifiers.filter { $0.hasPrefix("terminal-") && !issued.contains($0) }
            if !obsolete.isEmpty { driver.remove(identifiers: obsolete) }
        }
    }

    func clear() {
        lifetime = UUID().uuidString
        incarnations.removeAll()
        if !issued.isEmpty {
            driver.remove(identifiers: Array(issued))
            issued.removeAll()
        }
        alerts.removeAll()
    }

    func alert(_ text: String?, session: RuntimeSession, cue: Cue) {
        post(heading: nil, body: text, session: session, cue: cue, alert: true)
    }

    func withdrawEnded(_ session: RuntimeSession) {
        guard !issued.isEmpty else { return }
        let identifier = identifier(session)
        guard issued.contains(identifier), !session.attention || (alerts.contains(identifier) && session.waiting == nil) else { return }
        alerts.remove(identifier)
        issued.remove(identifier)
        driver.remove(identifiers: [identifier])
    }

    @discardableResult
    func post(heading: String?, body: String?, session: RuntimeSession, cue: Cue, alert: Bool = false) -> Task<Void, Never>? {
        let identifier = identifier(session)
        let id = session.id
        let incarnation = session.incarnationId
        guard incarnations[id] == incarnation,
              issued.contains(identifier) || issued.count < 256,
              pending.count < 32, pending.insert(identifier).inserted else { return nil }
        issued.insert(identifier)
        if alert {
            alerts.insert(identifier)
        } else {
            alerts.remove(identifier)
        }
        let heading = nonEmpty(heading).flatMap { $0 == session.name ? nil : $0 }
        let body = nonEmpty(body)
        let content = UNMutableNotificationContent()
        content.title = String(session.name.prefix(1024))
        content.subtitle = [body == nil ? nil : heading, session.otherComputer].compactMap(\.self).joined(separator: " · ")
        content.body = body ?? heading ?? ""
        content.sound = cue == .sound ? .default : nil
        content.interruptionLevel = cue == .list ? .passive : .active
        content.threadIdentifier = session.hostDeviceId ?? ""
        content.userInfo = [Self.terminalKey: session.id]
        let epoch = accountEpoch
        let request = UNNotificationRequest(identifier: identifier, content: content, trigger: nil)
        return Task { [weak self, driver, authorization] in
            @MainActor func current() -> Bool {
                self?.accountEpoch == epoch && self?.issued.contains(identifier) == true && self?.incarnations[id] == incarnation
            }
            defer {
                self?.pending.remove(identifier)
                if !current() { driver.remove(identifiers: [identifier]) }
            }
            let status = await driver.authorizationStatus()
            guard current() else { return }
            switch status {
            case .authorized, .provisional, .ephemeral: break
            case .notDetermined:
                // A background notice may wait for an existing prompt, never start one.
                guard let authorization, await (try? authorization.value) == true, current() else { return }
            case .denied:
                Logger.app.info("Terminal notification skipped because notifications are disabled")
                return
            @unknown default:
                Logger.app.warning("Terminal notification skipped for an unknown authorization status")
                return
            }
            do { try await driver.add(request) } catch {
                Logger.app.warning("Terminal notification failed: \(error.localizedDescription)")
            }
        }
    }

    func authorizationStatus() async -> UNAuthorizationStatus {
        await driver.authorizationStatus()
    }

    func requestAuthorization() async throws -> Bool {
        if let authorization { return try await authorization.value }
        let request = Task { [driver] in try await driver.requestAuthorization() }
        authorization = request
        defer { authorization = nil }
        return try await request.value
    }

    private func identifier(_ session: RuntimeSession) -> String {
        "terminal-\(lifetime)-\(accountEpoch)-\(session.id)-\(session.incarnationId)"
    }

    private func nonEmpty(_ value: String?) -> String? {
        guard let value, !value.isEmpty else { return nil }
        return String(value.prefix(1024))
    }
}
