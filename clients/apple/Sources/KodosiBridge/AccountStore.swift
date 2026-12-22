import Foundation
import Observation

@MainActor
@Observable
public final class AccountStore {
    public enum Deletion: Equatable, Sendable {
        case requested
        case confirming(URL?)
    }

    /// The approval of another device by the code that it shows.
    public enum Approval: Equatable, Sendable {
        case checking(code: String)
        case confirming(String, code: String)
        case approving(String)
        case approved(String)
        case failed(String)

        public var isBusy: Bool {
            switch self {
            case .checking, .approving: true
            case .confirming, .approved, .failed: false
            }
        }
    }

    public enum Offer: Equatable, Sendable {
        case requesting(UUID)
        case shown(qr: [String])
        case approved(String)
        case ended
        case failed(String)
    }

    public private(set) var userId: String?
    public private(set) var displayName: String?
    public private(set) var authResolved = false
    public private(set) var localDeviceEnrolled = false
    public private(set) var selfDeviceId: String?
    public private(set) var stage: SignInStage = .idle
    public private(set) var devices: [MyDeviceEntry] = []
    public private(set) var onlineHosts: Set<String> = []
    public private(set) var deviceRequests: [DeviceLinkRequest] = []
    public private(set) var pendingReset: DeviceReset?
    public private(set) var approval: Approval?
    public private(set) var offer: Offer?
    public private(set) var creatingRecoveryKey = false
    public private(set) var newRecoveryKey: String?
    public private(set) var deletion: Deletion?
    public private(set) var deletionPage: URL?
    public private(set) var signInPage: URL?
    public private(set) var restoring: String?
    public private(set) var credentialStore: String?
    public private(set) var credentialFolder: String?
    public private(set) var online = true

    /// Whether the person sees the sign-in with its failures, which else come as a notice.
    @ObservationIgnored public var showsSignIn: () -> Bool = { false }
    /// The sign-in, or the way to trust this device, that the person started last. An answer for an earlier one comes too late.
    @ObservationIgnored private var attempt: UUID?
    @ObservationIgnored private var deletionAttempt: UUID?
    @ObservationIgnored private let commands: CommandSink
    @ObservationIgnored private let browser: String

    public init(commands: CommandSink, browser: String) {
        self.commands = commands
        self.browser = browser
    }

    public var isReady: Bool {
        userId != nil && localDeviceEnrolled
    }

    public var needsOnboarding: Bool {
        authResolved && !isReady
    }

    public var signingIn: Bool {
        stage == .finalizing || restoring != nil
    }

    public var restoringNote: String? {
        switch restoring {
        case "offline": String(localized: "Kodosi signs you in when it reaches the server.", bundle: .module)
        case "updateRequired": String(localized: "Update Kodosi to sign in.", bundle: .module)
        case "unavailable": String(localized: "The Kodosi server does not answer. Kodosi tries again.", bundle: .module)
        case "unreadable":
            String(localized: "Kodosi cannot open the Keychain, where it keeps your sign-in. Kodosi tries again.", bundle: .module)
        default: nil
        }
    }

    public var selfName: String {
        let name = displayName?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return name.isEmpty ? String(localized: "You", bundle: .module) : name
    }

    public var orderedDevices: [MyDeviceEntry] {
        devices.filter { $0.deviceId == selfDeviceId }
            + devices.filter { $0.deviceId != selfDeviceId && !$0.recoveryKey }
            + devices.filter(\.recoveryKey)
    }

    public var otherDeviceReset: DeviceReset? {
        pendingReset.flatMap { $0.thisDevice ? nil : $0 }
    }

    public var hasRecoveryKey: Bool {
        devices.contains(where: \.recoveryKey)
    }

    public var computers: [MyDeviceEntry] {
        devices.filter { onlineHosts.contains($0.deviceId) && $0.deviceId != selfDeviceId && !$0.recoveryKey }
            .sorted { $0.label.localizedStandardCompare($1.label) == .orderedAscending }
    }

    /// The device that waits for the person to say yes.
    public var deviceToConfirm: String? {
        if case let .confirming(device, _) = approval { device } else { nil }
    }

    public var hasOtherDevices: Bool {
        devices.contains { $0.deviceId != selfDeviceId && !$0.recoveryKey }
    }

    public func receiveConnection(_ event: RuntimeEvent) throws {
        if event.type == "connection.state" {
            online = try event.value("online", as: Bool.self)
        }
    }

    public func retryConnection() {
        commands.perform("connection.retry")
    }

    public func canRemove(_ device: MyDeviceEntry) -> Bool {
        localDeviceEnrolled && device.deviceId != selfDeviceId
    }

    public func deletionSummary(projects: [ProjectEntry], terminals: String) -> String {
        let owned = projects.filter { $0.ownerUserId == userId }.map(\.name)
        var parts = [String(localized: "Kodosi deletes your devices, friends and sharing. What you wrote in other projects stays there.", bundle: .module)]
        if !owned.isEmpty {
            parts.append(String(localized: "These projects close for everyone in them: \(owned.formatted(.list(type: .and))).", bundle: .module))
        }
        parts.append(String(localized: "Your notes stay on this device.", bundle: .module))
        parts.append(terminals)
        return parts.joined(separator: "\n\n")
    }

    public func reset(userId: String?) {
        self.userId = userId
        displayName = nil
        authResolved = false
        localDeviceEnrolled = false
        selfDeviceId = nil
        devices = []
        onlineHosts = []
        deviceRequests = []
        pendingReset = nil
        approval = nil
        offer = nil
        creatingRecoveryKey = false
        newRecoveryKey = nil
        endDeletion()
        signInPage = nil
        restoring = nil
        credentialStore = nil
        credentialFolder = nil
        online = true
        if !stage.isPending {
            stage = .idle
        } else if case .trustingDevice = stage {
            attempt = nil
        }
    }

    public func receiveAuth(_ event: RuntimeEvent) throws {
        if event.type != "auth.restoring", event.type != "auth.deletion_pending" {
            restoring = nil
        }
        switch event.type {
        case "auth.ready": try receiveReady(event)
        case "auth.required": receiveRequired(event)
        case "auth.restoring":
            restoring = event.string("reason")
            receivePlace(event)
            if stage == .finalizing {
                stage = .idle
            }
        case "auth.browser":
            let url = event.string("url").flatMap(ExternalAuthURL.parse)
            stage = .awaitingBrowser(url)
            signInPage = url
        case "auth.finalizing":
            stage = .finalizing
            signInPage = nil
        case "auth.deletion_pending":
            let page = event.string("confirmationUri").flatMap(ExternalAuthURL.parse)
            deletion = .confirming(page)
            deletionPage = page
        default:
            break
        }
    }

    public func receiveDevices(_ event: RuntimeEvent) throws {
        switch event.type {
        case "devices.list": try receiveList(event)
        case "devices.link.snapshot":
            deviceRequests = try event.value("requests")
        case "devices.hosts":
            onlineHosts = try Set(event.value("deviceIds", as: [String].self))
        case "devices.link.offerResolved":
            guard case .shown = offer else { break }
            if event.string("outcome") == "approved" {
                offer = .approved(event.string("deviceLabel") ?? "")
            } else {
                offer = event.string("message").map(Offer.failed) ?? .ended
            }
        case "devices.link.selfResolved":
            if case .trustingDevice = stage, event.string("outcome") != "approved" {
                stage = .trustingDevice(.choose)
            }
            commands.perform("devices.refresh")
        case "devices.link.resolved":
            commands.perform("devices.refresh")
        default:
            break
        }
    }

    private func receiveList(_ event: RuntimeEvent) throws {
        selfDeviceId = event.string("selfDeviceId")
        localDeviceEnrolled = try event.value("localDeviceEnrolled")
        devices = try event.value("devices")
        pendingReset = try event.payload["reset"].map { try $0.decode(as: DeviceReset?.self) } ?? nil
        guard case let .trustingDevice(trust) = stage else { return }
        if localDeviceEnrolled {
            stage = .signedIn
        } else if let reset = pendingReset, reset.thisDevice {
            switch trust {
            case .choose, .resetting, .waiting: stage = .trustingDevice(.waiting(reset.readyAt))
            case .requesting, .pendingApproval, .joining, .recovering, .failed: break
            }
        } else if case .waiting = trust {
            stage = .trustingDevice(.choose)
        }
    }

    private static func rows(of event: RuntimeEvent) -> [String] {
        (try? event.value("qr", as: [String].self)) ?? []
    }

    private func receiveReady(_ event: RuntimeEvent) throws {
        guard event.string("userId") == userId else {
            throw RuntimeError.invalidResponse(String(localized: "Kodosi got an answer for a different account.", bundle: .module))
        }
        authResolved = true
        signInPage = nil
        receivePlace(event)
        if let name = event.string("displayName") {
            displayName = name
        }
        localDeviceEnrolled = event.payload["enrolled"] != .bool(false)
        if localDeviceEnrolled {
            stage = .signedIn
        } else if case .trustingDevice = stage {
        } else {
            stage = .trustingDevice(.choose)
        }
    }

    private func receivePlace(_ event: RuntimeEvent) {
        credentialStore = event.string("credentialStore")
        credentialFolder = event.string("credentialFolder")
    }

    private func receiveRequired(_ event: RuntimeEvent) {
        authResolved = true
        credentialStore = nil
        credentialFolder = nil
        endDeletion()
        signInPage = nil
        if case .failed = stage {} else {
            stage = .idle
        }
        switch event.string("reason") {
        case "expired": commands.onFailure(String(localized: "Your sign-in has ended. Sign in again.", bundle: .module))
        case "accountDeleted": commands.onFailure(String(localized: "Your Kodosi account is deleted.", bundle: .module))
        case "accountBanned":
            commands.onFailure(String(
                localized: "This account is banned because it tried too many user names. Ask the operator of this Kodosi server to remove the ban.",
                bundle: .module,
            ))
        default: break
        }
    }

    public func signIn() {
        switch stage {
        case .starting, .awaitingBrowser, .finalizing, .trustingDevice:
            return
        case .idle, .failed, .signedIn:
            if userId != nil, !localDeviceEnrolled {
                stage = .trustingDevice(.choose)
            } else {
                restartSignIn()
            }
        }
    }

    public func restartSignIn() {
        attempt = UUID()
        stage = .starting
        askSignIn("auth.login.start", ["browser": .string(browser), "language": .string(AppLanguage.current)])
    }

    public func finishSignIn(with answer: URL) {
        guard case .awaitingBrowser = stage else { return }
        signInPage = nil
        askSignIn("auth.login.finish", ["url": .string(answer.absoluteString)])
    }

    private func askSignIn(_ type: String, _ fields: [String: JSONValue]) {
        commands.request(type, fields) { [weak self, attempt] result in
            guard let self, self.attempt == attempt, case let .failure(error) = result else { return }
            self.attempt = nil
            stage = .failed(message: error.localizedDescription, completed: stage.completedSteps)
            signInPage = nil
            if !showsSignIn() { commands.report(error) }
        }
    }

    public func cancelSignIn() {
        switch stage {
        case .starting, .awaitingBrowser, .finalizing:
            endSignIn()
            commands.perform("auth.login.cancel")
        case .trustingDevice, .idle, .signedIn, .failed:
            break
        }
    }

    public func closeSignIn() {
        if !stage.isPending {
            stage = .idle
        }
    }

    public func endSignIn() {
        attempt = nil
        stage = .idle
        signInPage = nil
    }

    public func failSignIn(_ message: String) {
        endSignIn()
        commands.perform("auth.login.cancel")
        stage = .failed(message: message, completed: 0)
    }

    public func requestDeviceApproval() {
        trust(.requesting, by: "devices.link.startSelf", answered: linkStarted)
    }

    public func cancelDeviceApproval() {
        chooseTrust()
        commands.perform("devices.link.cancelSelf")
    }

    private func linkStarted(_ answer: RuntimeEvent) {
        let code = answer.string("code").map { DeviceTrust.pendingApproval(code: $0, qr: Self.rows(of: answer)) }
        stage = .trustingDevice(code ?? .joining)
    }

    /// Asks for one way to trust this device. What goes wrong shows in its place.
    private func trust(_ way: DeviceTrust, by type: String, _ fields: [String: JSONValue] = [:],
                       answered: @escaping (RuntimeEvent) -> Void = { _ in })
    {
        let attempt = UUID()
        self.attempt = attempt
        stage = .trustingDevice(way)
        commands.request(type, fields) { [weak self] result in
            guard let self, self.attempt == attempt, case .trustingDevice = stage else { return }
            switch result {
            case let .success(answer): answered(answer)
            case let .failure(error): stage = .trustingDevice(.failed(error.localizedDescription))
            }
        }
    }

    @discardableResult
    public func joinDevice(scanned code: String) -> Bool {
        switch stage {
        case .trustingDevice(.choose), .trustingDevice(.pendingApproval), .trustingDevice(.failed):
            trust(.joining, by: "devices.link.startSelf", ["code": .string(code)], answered: linkStarted)
            return true
        default:
            return false
        }
    }

    public func offerDevice() {
        let request = UUID()
        offer = .requesting(request)
        commands.request("devices.link.offer") { [weak self] result in
            guard let self, offer == .requesting(request) else { return }
            offer = switch result {
            case let .success(answer): .shown(qr: Self.rows(of: answer))
            case let .failure(error): .failed(error.localizedDescription)
            }
        }
    }

    public func endOffer() {
        switch offer {
        case .requesting, .shown: commands.perform("devices.link.offer.cancel")
        case .approved, .ended, .failed, nil: break
        }
        offer = nil
    }

    public func useRecoveryKey(_ key: String) {
        let key = key.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !key.isEmpty else { return }
        trust(.recovering, by: "devices.recovery.use", ["key": .string(key)])
    }

    public func startFresh() {
        trust(.resetting, by: "devices.reset")
    }

    public func stopReset() {
        guard let reset = pendingReset else { return }
        commands.request("devices.reset.cancel", ["resetId": .string(reset.resetId)]) { [weak self] result in
            guard let self, case let .failure(error) = result else { return }
            if case .trustingDevice = stage {
                stage = .trustingDevice(.failed(error.localizedDescription))
            } else {
                commands.report(error)
            }
        }
    }

    public func chooseTrust() {
        attempt = nil
        stage = .trustingDevice(.choose)
    }

    public func signOut() {
        commands.perform("auth.logout")
    }

    public func refreshDevices() async {
        _ = try? await commands.request("devices.refresh")
    }

    public func checkDevice(code: String) {
        let code = code.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !code.isEmpty, approval?.isBusy != true else { return }
        approval = .checking(code: code)
        commands.request("devices.link.check", ["code": .string(code)]) { [weak self] result in
            guard let self, approval == .checking(code: code) else { return }
            approval = switch result {
            case let .success(answer): .confirming(answer.string("deviceLabel") ?? "", code: code)
            case let .failure(error): .failed(error.localizedDescription)
            }
        }
    }

    public func confirmApproval() {
        guard case let .confirming(device, code) = approval else { return }
        approval = .approving(device)
        commands.request("devices.link.approve", ["code": .string(code)]) { [weak self] result in
            guard let self, approval == .approving(device) else { return }
            approval = switch result {
            case .success: .approved(device)
            case let .failure(error): .failed(error.localizedDescription)
            }
        }
    }

    public func finishApproval() {
        approval = nil
    }

    public func revokeDevice(_ device: MyDeviceEntry) {
        commands.perform("devices.revoke", ["deviceId": .string(device.deviceId)])
    }

    public func createRecoveryKey() {
        guard !creatingRecoveryKey else { return }
        creatingRecoveryKey = true
        commands.request("devices.recovery.create") { [weak self] result in
            guard let self, creatingRecoveryKey else { return }
            creatingRecoveryKey = false
            switch result {
            case let .success(answer): newRecoveryKey = answer.string("key")
            case let .failure(error): commands.report(error)
            }
        }
    }

    public func dismissRecoveryKey() {
        newRecoveryKey = nil
    }

    public func deleteAccount() {
        guard deletion == nil else { return }
        let attempt = UUID()
        deletionAttempt = attempt
        deletion = .requested
        commands.request("auth.deleteAccount") { [weak self] result in
            guard let self, deletionAttempt == attempt, case let .failure(error) = result else { return }
            endDeletion()
            commands.report(error)
        }
    }

    public func cancelAccountDeletion() {
        endDeletion()
        commands.perform("auth.deleteAccount.cancel")
    }

    private func endDeletion() {
        deletionAttempt = nil
        deletion = nil
        deletionPage = nil
    }

    public func closeDeletionPage() {
        deletionPage = nil
    }

    public func reopenDeletionPage() {
        if case let .confirming(page) = deletion {
            deletionPage = page
        }
    }
}
