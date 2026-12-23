import Foundation
import KodosiBridge
@testable import KodosiMobileCore
import SwiftUI
import Testing
import UIKit

struct SettingsTests {
    @Test(.timeLimit(.minutes(1))) func `a cancelled unlock asks again only when Kodosi comes back`() async throws {
        let suite = "SettingsTests.cancel"
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set(true, forKey: AppLock.storageKey)
        var questions = 0
        let lock = AppLock(defaults: defaults, canProve: { true }, ask: {
            questions += 1
            return .refused
        })
        lock.sceneChanged(to: .active)
        await lock.authentication?.value
        lock.sceneChanged(to: .inactive)
        lock.sceneChanged(to: .active)
        await lock.authentication?.value
        #expect(questions == 1)
        #expect(lock.locked)
        let left = ContinuousClock.now
        lock.sceneChanged(to: .background, now: left)
        lock.sceneChanged(to: .active, now: left + .seconds(1))
        await lock.authentication?.value
        #expect(questions == 2)
    }

    @Test func `a lock that the device can no longer prove turns off instead of staying on`() throws {
        let suite = "SettingsTests.passcode"
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set(true, forKey: AppLock.storageKey)
        var proves = true
        let lock = AppLock(defaults: defaults, canProve: { proves }, ask: { .refused })
        #expect(lock.enabled && lock.locked)
        proves = false
        lock.sceneChanged(to: .active)
        #expect(!lock.enabled && !lock.locked)
        #expect(!defaults.bool(forKey: AppLock.storageKey))
    }

    @Test func `the lock covers what Kodosi presents and takes the keys only while it is locked`() throws {
        let scene = try #require(UIApplication.shared.connectedScenes.lazy.compactMap { $0 as? UIWindowScene }.first)
        let main = UIWindow(windowScene: scene)
        main.rootViewController = UIViewController()
        main.makeKeyAndVisible()
        defer { main.isHidden = true }
        let field = UITextField()
        main.addSubview(field)
        let anchor = WindowAnchor(level: .alert + 1)
        main.addSubview(anchor)
        anchor.show({ UIViewController() }, takesKeys: false)
        let cover = try #require(anchor.shown)
        #expect(!cover.isHidden && cover.windowLevel > .alert)
        #expect(main.isKeyWindow && field.becomeFirstResponder())
        anchor.show({ UIViewController() }, takesKeys: true)
        #expect(cover.isKeyWindow && !field.isFirstResponder)
        anchor.show(nil, takesKeys: false)
        #expect(cover.isHidden && anchor.shown == nil)
        #expect(main.isKeyWindow)
    }
}
