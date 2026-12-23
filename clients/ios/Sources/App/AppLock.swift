import KodosiDesign
import LocalAuthentication
import SwiftUI

@Observable
final class AppLock {
    static let storageKey = "privacy.lock"
    nonisolated static let away: Duration = .seconds(60)

    enum Proof {
        case faceID
        case touchID
        case opticID
        case passcode

        static var current: Proof? {
            let context = LAContext()
            guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) else { return nil }
            guard context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil) else { return .passcode }
            return switch context.biometryType {
            case .faceID: .faceID
            case .touchID: .touchID
            case .opticID: .opticID
            default: .passcode
            }
        }
    }

    enum Answer {
        case proved
        case refused
        case interrupted
    }

    private(set) var locked: Bool
    private(set) var enabled: Bool
    @ObservationIgnored private var left: ContinuousClock.Instant?
    @ObservationIgnored private(set) var authentication: Task<Void, Never>?
    @ObservationIgnored private var asked = false
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let canProve: () -> Bool
    @ObservationIgnored private let ask: @MainActor () async -> Answer

    init(
        defaults: UserDefaults = .standard,
        canProve: @escaping () -> Bool = { Proof.current != nil },
        ask: @escaping @MainActor () async -> Answer = AppLock.askOwner,
    ) {
        self.defaults = defaults
        self.canProve = canProve
        self.ask = ask
        let enabled = defaults.bool(forKey: Self.storageKey)
        self.enabled = enabled
        locked = enabled
    }

    nonisolated static func locks(enabled: Bool, left: ContinuousClock.Instant?, now: ContinuousClock.Instant) -> Bool {
        guard enabled, let left else { return false }
        return left.duration(to: now) >= away
    }

    func covers(_ phase: ScenePhase) -> Bool {
        locked || (enabled && phase != .active)
    }

    func sceneChanged(to phase: ScenePhase, now: ContinuousClock.Instant = .now) {
        switch phase {
        case .background:
            left = left ?? now
            asked = false
        case .active:
            if enabled, !canProve() {
                turnOff()
            }
            if Self.locks(enabled: enabled, left: left, now: now) {
                locked = true
            }
            left = nil
            if locked, !asked {
                unlock()
            }
        default:
            break
        }
    }

    func unlock() {
        guard locked, authentication == nil else { return }
        guard canProve() else {
            turnOff()
            return
        }
        asked = true
        authentication = Task {
            let answer = await ask()
            authentication = nil
            switch answer {
            case .proved: locked = false
            case .refused: break
            case .interrupted: asked = false
            }
        }
    }

    func turn(on: Bool) async {
        if on, !canProve() {
            return
        }
        if on, await ask() != .proved {
            return
        }
        enabled = on
        defaults.set(on, forKey: Self.storageKey)
    }

    private func turnOff() {
        enabled = false
        locked = false
        defaults.set(false, forKey: Self.storageKey)
    }

    static func askOwner() async -> Answer {
        let reason = String(localized: "Unlock Kodosi to see your sessions.")
        do {
            return try await LAContext().evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)
                ? .proved : .refused
        } catch let error as LAError where [.systemCancel, .appCancel, .notInteractive].contains(error.code) {
            return .interrupted
        } catch {
            return .refused
        }
    }
}

struct LockCover: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme

    var body: some View {
        ZStack {
            GroundBackdrop()
            VStack(spacing: 20) {
                KodosiWordmark(size: 30)
                if model.lock.locked {
                    Text("Kodosi is locked")
                        .appTextStyle(.body)
                        .foregroundStyle(theme.colors.inkMuted)
                    Button("Unlock") { model.lock.unlock() }
                        .buttonStyle(.kodosi(.primary, size: .large))
                        .accessibilityIdentifier("lock.unlock")
                }
            }
            .padding(32)
        }
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityIdentifier("lock.cover")
        .onAppear { model.lock.unlock() }
    }
}
