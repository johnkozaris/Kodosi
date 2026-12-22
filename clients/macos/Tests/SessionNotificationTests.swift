import Foundation
import KodosiBridge
import KodosiDesign
@testable import KodosiDesktopCore
import Observation
import Testing
import UserNotifications

@Observable
private final class NotificationDriver: DesktopNotificationDriving {
    private(set) var posted: [UNNotificationRequest] = []
    private(set) var withdrawn: [String] = []
    private(set) var prompts = 0
    private let answer = AsyncStream<Bool>.makeStream()
    private let status = AsyncStream<UNAuthorizationStatus>.makeStream()
    private let delivery = AsyncStream<Void>.makeStream()
    let delaysDelivery: Bool
    let delaysAuthorization: Bool

    init(delaysDelivery: Bool = false, delaysAuthorization: Bool = false) {
        self.delaysDelivery = delaysDelivery
        self.delaysAuthorization = delaysAuthorization
    }

    func authorizationStatus() async -> UNAuthorizationStatus {
        guard delaysAuthorization else { return .authorized }
        var statuses = status.stream.makeAsyncIterator()
        return await statuses.next() ?? .denied
    }

    func requestAuthorization() async throws -> Bool {
        prompts += 1
        var answers = answer.stream.makeAsyncIterator()
        return await answers.next() ?? false
    }

    func allow() {
        answer.continuation.yield(true)
        answer.continuation.finish()
    }

    func add(_ request: UNNotificationRequest) async {
        posted.append(request)
        if delaysDelivery {
            var pending = delivery.stream.makeAsyncIterator()
            _ = await pending.next()
        }
    }

    func identifiers() async -> [String] { [] }

    func remove(identifiers: [String]) {
        withdrawn.append(contentsOf: identifiers)
    }

    func finishAuthorization(_ result: UNAuthorizationStatus = .authorized) {
        status.continuation.yield(result)
    }

    func finishDelivery() {
        delivery.continuation.finish()
    }
}

@Test(.timeLimit(.minutes(1))) func `a background notification never starts a permission request`() async throws {
    let driver = NotificationDriver(delaysAuthorization: true)
    let notifications = SessionNotifications(driver: driver)
    let session = try runtimeSession(kind: "local", connection: "local")
    notifications.reconcile(sessions: [session], accountEpoch: 1)
    let post = try #require(notifications.post(heading: nil, body: "ready", session: session, cue: .banner))
    driver.finishAuthorization(.notDetermined)
    driver.allow()
    await post.value
    #expect(driver.prompts == 0)
    #expect(driver.posted.isEmpty)
}

@Test(.timeLimit(.minutes(1))) func `a notification may use a permission answer the person already requested`() async throws {
    let driver = NotificationDriver(delaysAuthorization: true)
    let notifications = SessionNotifications(driver: driver)
    let session = try runtimeSession(kind: "local", connection: "local")
    notifications.reconcile(sessions: [session], accountEpoch: 1)
    let request = Task.immediate { try await notifications.requestAuthorization() }
    let post = try #require(notifications.post(heading: nil, body: "ready", session: session, cue: .banner))
    driver.finishAuthorization(.notDetermined)
    driver.allow()
    let allowed = try await request.value
    await post.value
    #expect(allowed && driver.posted.count == 1)
    #expect(driver.prompts == 1)
}

@Test(.timeLimit(.minutes(1))) func `session notification pending authorization cannot cross restart or account`() async throws {
    let driver = NotificationDriver(delaysAuthorization: true)
    let notifications = SessionNotifications(driver: driver)
    let session = try runtimeSession(kind: "local", connection: "local")
    notifications.reconcile(sessions: [session], accountEpoch: 1)
    let first = try #require(notifications.post(heading: nil, body: "old", session: session, cue: .banner))
    notifications.clear()
    notifications.reconcile(sessions: [session], accountEpoch: 1)
    driver.finishAuthorization()
    await first.value
    #expect(driver.posted.isEmpty)
    let second = try #require(notifications.post(heading: nil, body: "another account", session: session, cue: .banner))
    notifications.reconcile(sessions: [session], accountEpoch: 2)
    driver.finishAuthorization()
    await second.value
    #expect(driver.posted.isEmpty)
}

@Test(.timeLimit(.minutes(1))) func `session notification coalesces and bounds inflight work`() async throws {
    let driver = NotificationDriver(delaysDelivery: true)
    let notifications = SessionNotifications(driver: driver)
    let sessions = try (0 ..< 40).map { _ in try runtimeSession(UUIDv7.generate(), kind: "local", connection: "local") }
    notifications.reconcile(sessions: sessions, accountEpoch: 1)
    for session in sessions {
        notifications.post(heading: String(repeating: "x", count: 2000), body: "ready", session: session, cue: .banner)
        notifications.post(heading: nil, body: "duplicate", session: session, cue: .banner)
    }
    for await count in Observations({ driver.posted.count }) where count >= 32 { break }
    #expect(Set(driver.posted.map(\.identifier)).count == 32)
    #expect(driver.posted.allSatisfy { $0.content.subtitle.count == 1024 })
    notifications.clear()
    driver.finishDelivery()
}

@Test(.timeLimit(.minutes(1))) func `session notification withdraws on replacement and on another account`() async throws {
    let driver = NotificationDriver()
    let notifications = SessionNotifications(driver: driver)
    let session = try runtimeSession(kind: "local", connection: "local")
    notifications.reconcile(sessions: [session], accountEpoch: 1)
    await notifications.post(heading: nil, body: "ready", session: session, cue: .banner)?.value
    #expect(driver.posted.count == 1)
    let old = try #require(driver.posted.first?.identifier)
    let replacement = try JSONDecoder().decode(RuntimeSession.self, from: JSONEncoder().encode([
        "id": JSONValue.string(session.id), "incarnationId": .string(UUIDv7.generate()),
        "kind": .string("local"), "name": .string("Replacement"), "isOwner": .bool(true),
        "status": .string("running"), "attention": .bool(false), "hidden": .bool(false), "working": .bool(false),
        "connectionState": .string("local"), "sharedWith": .array([]), "shownFace": .string("terminal"),
    ]))
    notifications.reconcile(sessions: [replacement], accountEpoch: 1)
    #expect(driver.withdrawn.contains(old))
    await notifications.post(heading: nil, body: "new", session: replacement, cue: .banner)?.value
    #expect(driver.posted.count == 2)
    let current = try #require(driver.posted.last?.identifier)
    notifications.reconcile(sessions: [replacement], accountEpoch: 2)
    #expect(driver.withdrawn.contains(current))
}
