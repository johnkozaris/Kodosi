@testable import KodosiDesktopCore
import Testing

@MainActor
private final class UpdateDriver: AppUpdateDriver {
    var ready: ((Bool, @escaping () -> Void) -> Void)?
    var willInstall: (() -> Void)?
    var abort: (() -> Void)?
    var installs = 0

    func setHandlers(
        willInstallOnQuit: @escaping @MainActor (Bool, @escaping () -> Void) -> Void,
        willInstall: @escaping @MainActor () -> Void,
        aborted: @escaping @MainActor () -> Void,
    ) {
        ready = willInstallOnQuit
        self.willInstall = willInstall
        abort = aborted
    }

    func start() throws -> Bool {
        true
    }

    func setAutomatic(_: Bool) {}
    func check() {}
    func checkInBackground() {}

    func stage() {
        ready?(true) { [weak self] in self?.installs += 1 }
    }

    func started(locallyQuiet: @escaping () -> Bool = { true }) -> AppUpdater {
        let updater = AppUpdater(driver: self, info: ["SUFeedURL": "https://example.com", "SUPublicEDKey": "test"],
                                 locallyQuiet: locallyQuiet)
        updater.start()
        return updater
    }
}

@MainActor
@Test func `a Sparkle retry after a cancelled quit still preserves sessions for update`() {
    let driver = UpdateDriver()
    let updater = driver.started()
    updater.restart()
    driver.willInstall?()
    updater.terminationRequested()
    updater.restartCancelled()
    #expect(updater.restarting)
    driver.abort?()
    #expect(!updater.restarting && updater.canAct)
}

@MainActor
@Test func `local input vetoes an outdated quiet report before install and termination`() {
    @MainActor
    final class Input {
        var age = 90.0
        var canSend = false
        var retry: (@MainActor () -> Void)?
    }
    let input = Input()
    let source = PresenceSource(
        isActive: { true },
        secondsSinceInput: { input.age },
        after: { _, action in
            input.retry = action
            return {}
        },
        nextInput: { _ in {} },
    )
    let presence = PresenceReporter(source: source) { _ in input.canSend }
    let driver = UpdateDriver()
    let updater = driver.started { presence.quietForRestart }
    updater.quiet = true
    presence.connected(awaySeconds: 60)
    #expect(!presence.quietForRestart)
    input.canSend = true
    input.retry?()
    #expect(presence.quietForRestart)
    input.age = 0
    driver.stage()
    #expect(driver.installs == 0 && updater.waiting)
    updater.quiet = false
    input.age = 90
    updater.quiet = true
    #expect(driver.installs == 1)
    input.age = 0
    #expect(!updater.canRestartQuietly)
    presence.disconnected()
    input.age = 90
    #expect(!presence.quietForRestart)
}
