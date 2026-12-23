import Foundation
import KodosiBridge
@testable import KodosiDesktopCore
import Testing
import UserNotifications

private final class NotificationDriver: DesktopNotificationDriving {
    private(set) var posted: [UNNotificationRequest] = []
    private(set) var withdrawn: [String] = []
    private(set) var prompts = 0
    private let status = AsyncStream<UNAuthorizationStatus>.makeStream()

    func authorizationStatus() async -> UNAuthorizationStatus {
        var statuses = status.stream.makeAsyncIterator()
        return await statuses.next() ?? .denied
    }

    func answer(_ status: UNAuthorizationStatus) {
        self.status.continuation.yield(status)
    }

    func requestAuthorization() async throws -> Bool {
        prompts += 1
        return false
    }

    func add(_ request: UNNotificationRequest) async {
        posted.append(request)
    }

    func identifiers() async -> [String] { [] }

    func remove(identifiers: [String]) {
        withdrawn.append(contentsOf: identifiers)
    }
}

@Test(.timeLimit(.minutes(1))) func `a notification asks for no permission and never crosses a restart or an account`() async throws {
    let driver = NotificationDriver()
    let notifications = SessionNotifications(driver: driver)
    let session = try runtimeSession(kind: "local", connection: "local")
    func post(_ status: UNAuthorizationStatus, meanwhile change: () -> Void = {}) async throws {
        let post = try #require(notifications.post(heading: nil, body: "ready", session: session, cue: .banner))
        change()
        driver.answer(status)
        await post.value
    }
    notifications.reconcile(sessions: [session], accountEpoch: 1)
    try await post(.notDetermined)
    try await post(.authorized) {
        notifications.clear()
        notifications.reconcile(sessions: [session], accountEpoch: 1)
    }
    try await post(.authorized) { notifications.reconcile(sessions: [session], accountEpoch: 2) }
    #expect(driver.posted.isEmpty && driver.prompts == 0)

    try await post(.authorized)
    let shown = try #require(driver.posted.first?.identifier)
    notifications.reconcile(sessions: [session], accountEpoch: 3)
    #expect(driver.withdrawn.contains(shown))
}
