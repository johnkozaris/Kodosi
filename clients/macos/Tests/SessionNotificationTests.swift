import Foundation
import KodosiBridge
@testable import KodosiDesktopCore
import Testing
import UserNotifications

private final class NotificationDriver: DesktopNotificationDriving {
    private(set) var posted: [UNNotificationRequest] = []
    private(set) var withdrawn: [String] = []
    private(set) var prompts = 0
    var status = UNAuthorizationStatus.notDetermined
    /// Happens while the system looks up what the person allows.
    var meanwhile: () -> Void = {}

    func authorizationStatus() async -> UNAuthorizationStatus {
        meanwhile()
        return status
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
    var fields = sessionFields("waiting", kind: "local", connection: "local")
    fields["attention"] = true
    fields["waiting"] = "blocked"
    let session = try JSONDecoder().decode(RuntimeSession.self, from: JSONEncoder().encode(fields))
    func call() async throws {
        notifications.follow([session])
        try notifications.receive(runtimeEvent("term.attention", fields: ["sessionId": "waiting", "cue": "banner"]))
        try await #require(notifications.shown["waiting"]?.delivery).value
    }
    try await call()
    driver.status = .authorized
    driver.meanwhile = {
        notifications.follow([])
        notifications.follow([session])
    }
    try await call()
    #expect(driver.posted.isEmpty && driver.prompts == 0)

    driver.meanwhile = {}
    try await call()
    let shown = try #require(driver.posted.first?.identifier)
    notifications.follow([])
    #expect(driver.withdrawn.contains(shown))
}
