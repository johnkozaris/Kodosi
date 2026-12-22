import Foundation
@preconcurrency import UserNotifications

protocol DesktopNotificationDriving: Sendable {
    func authorizationStatus() async -> UNAuthorizationStatus
    func requestAuthorization() async throws -> Bool
    func add(_ request: UNNotificationRequest) async throws
    func identifiers() async -> [String]
    func remove(identifiers: [String])
}

nonisolated struct SystemNotificationDriver: DesktopNotificationDriving {
    private var center: UNUserNotificationCenter {
        UNUserNotificationCenter.current()
    }

    func authorizationStatus() async -> UNAuthorizationStatus {
        await center.notificationSettings().authorizationStatus
    }

    func requestAuthorization() async throws -> Bool {
        try await center.requestAuthorization(options: [.alert, .sound])
    }

    func add(_ request: UNNotificationRequest) async throws {
        try await center.add(request)
    }

    func identifiers() async -> [String] {
        let delivered = await center.deliveredNotifications().map(\.request.identifier)
        return await delivered + center.pendingNotificationRequests().map(\.identifier)
    }

    func remove(identifiers: [String]) {
        center.removePendingNotificationRequests(withIdentifiers: identifiers)
        center.removeDeliveredNotifications(withIdentifiers: identifiers)
    }
}
