import Foundation

public struct AgentInfo: Decodable, Equatable, Identifiable, Sendable {
    public var agent: String
    public var program: String
    public var installed: Bool
    public var accounts: [AgentAccount]
    public var install: String
    public var addsAccounts: Bool
    public var reportsUsage: Bool
    public var permissions: [AgentPermissions]
    public var outputs: [AgentOutput]
    public var defaultPermissions: AgentPermissions
    public var defaultOutput: AgentOutput
    public var fast: Bool
    public var chat: Bool
    public var ownChat: Bool
    public var dosi: Bool
    /// Nil until it said so, and while no view asks.
    public var models: AgentModels?
    /// It is asked for its models now.
    public var modelsPending: Bool
    /// Its versions, once the computer compared them.
    public var update: AgentUpdate?
    /// An install or update that runs, or that failed.
    public var task: AgentTask?

    public var id: String {
        agent
    }

    /// It is installed or updated now.
    public var setsUp: Bool {
        task != nil && task?.failure == nil
    }

    public var takesUpdate: Bool {
        !setsUp && update?.updateAvailable == true && update?.canUpdate == true
    }

    /// The accounts with a plan to show, or the first one while nobody is signed in.
    public var plans: [AgentAccount] {
        guard installed, reportsUsage else { return [] }
        let shown = accounts.filter { $0.usage != nil || $0.usagePending }
        return shown.isEmpty && accounts.allSatisfy { $0.identity == nil } ? Array(accounts.prefix(1)) : shown
    }
}

public struct AgentAccount: Decodable, Equatable, Identifiable, Sendable {
    public var name: String
    public var command: String
    public var identity: String?
    public var folder: String?
    public var usage: PlanUsage?
    /// Its plan was not read yet.
    public var usagePending: Bool

    public var id: String {
        name
    }

    public var signIn: String {
        folder ?? command
    }

    public func title(program: String) -> String {
        guard name != program else { return String(localized: "Default", bundle: .module) }
        var base = Substring(name)
        if base.count > program.count + 1, base.hasPrefix(program), ["-", "_"].contains(base.dropFirst(program.count).first) {
            base = base.dropFirst(program.count + 1)
        }
        return base.prefix(1).uppercased() + base.dropFirst()
    }
}

public struct AgentModels: Decodable, Equatable, Sendable {
    public var models: [AgentModel]
    private var efforts: [AgentEffort]

    public init(models: [AgentModel], efforts: [AgentEffort]) {
        self.models = models
        self.efforts = efforts
    }

    public func efforts(for model: String?) -> [AgentEffort] {
        models.first { $0.id == model }?.efforts ?? efforts
    }

    public func contexts(for model: String?) -> [ModelContext] {
        models.first { $0.id == model }?.contexts ?? []
    }
}

public struct AgentModel: Decodable, Equatable, Identifiable, Sendable {
    public var id: String
    public var label: String
    public var efforts: [AgentEffort]
    public var contexts: [ModelContext]

    public init(id: String, label: String, efforts: [AgentEffort], contexts: [ModelContext] = []) {
        self.id = id
        self.label = label
        self.efforts = efforts
        self.contexts = contexts
    }
}

public struct ModelContext: Decodable, Equatable, Identifiable, Sendable {
    public var id: String
    public var label: String
    public var costsMore: Bool
}

public struct AgentEffort: Decodable, Equatable, Identifiable, Sendable {
    public var id: String

    public init(id: String) {
        self.id = id
    }

    public init(from decoder: any Decoder) throws {
        id = try decoder.singleValueContainer().decode(String.self)
    }

    public var label: String {
        switch id {
        case "none": String(localized: "None", bundle: .module)
        case "minimal": String(localized: "Minimal", bundle: .module)
        case "low": String(localized: "Low", bundle: .module)
        case "medium": String(localized: "Medium", bundle: .module)
        case "high": String(localized: "High", bundle: .module)
        case "xhigh": String(localized: "Extra high", bundle: .module)
        case "max": String(localized: "Max", bundle: .module)
        default: id.prefix(1).uppercased() + id.dropFirst()
        }
    }
}

public struct AgentUpdate: Decodable, Equatable, Sendable {
    public var installedVersion: String?
    public var latestVersion: String?
    public var updateAvailable: Bool
    public var canUpdate: Bool
}

/// An install or update of an agent. It runs as long as it has no failure.
public struct AgentTask: Decodable, Equatable, Sendable {
    public enum Kind: String, Decodable, Sendable {
        case install, update
    }

    public struct Failure: Decodable, Equatable, Sendable {
        public var message: String
        /// What the person can run in a session to see more.
        public var command: String?
    }

    public var kind: Kind
    public var failure: Failure?
}

public struct PlanUsage: Decodable, Equatable, Sendable {
    public var limits: [UsageLimit]
    public var readAtMs: UInt64

    public func headline(for model: String?) -> UsageLimit? {
        UsageLimit.nearest(of: limits.filter { $0.model == nil || model == nil || $0.model == model })
    }

    public var stale: Bool {
        Date().timeIntervalSince1970 - Double(readAtMs) / 1000 > 60
    }
}

public struct UsageLimit: Decodable, Equatable, Identifiable, Sendable {
    public var minutes: Int?
    public var scope: String?
    public var model: String?
    public var used: Int
    public var level: UsageLevel
    public var resetsAtMs: UInt64?

    public var id: String {
        "\(minutes ?? 0):\(scope ?? "")"
    }

    public var resetsAt: Date? {
        resetsAtMs.map { Date(timeIntervalSince1970: Double($0) / 1000) }
    }

    private var hours: Int? {
        minutes.map { $0 / 60 }
    }

    public var window: String {
        if let scope {
            return minutes == nil ? scope : "\(scope) · \(period)"
        }
        return period
    }

    public var period: String {
        if let minutes, !minutes.isMultiple(of: 60) {
            return duration(minutes, width: .narrow)
        }
        switch hours {
        case nil: return String(localized: "month", bundle: .module)
        case 24: return String(localized: "day", bundle: .module)
        case 168: return String(localized: "week", bundle: .module)
        case let hours? where hours % 24 == 0: return String(localized: "\(hours / 24)d", bundle: .module)
        case let hours?: return String(localized: "\(hours)h", bundle: .module)
        }
    }

    private func duration(_ minutes: Int, width: Duration.UnitsFormatStyle.UnitWidth) -> String {
        Duration.seconds(minutes * 60).formatted(.units(allowed: [.minutes], width: width))
    }

    private var description: String {
        if let minutes, !minutes.isMultiple(of: 60) {
            return [scope, duration(minutes, width: .wide)].compactMap(\.self).joined(separator: ", ")
        }
        return switch (scope, hours) {
        case (nil, nil): String(localized: "This month", bundle: .module)
        case (nil, 168): String(localized: "This week", bundle: .module)
        case let (nil, hours?) where hours > 24 && hours % 24 == 0: String(localized: "Last \(hours / 24) days", bundle: .module)
        case let (nil, hours?): String(localized: "Last \(hours) hours", bundle: .module)
        case let (scope?, nil): String(localized: "\(scope), this month", bundle: .module)
        case let (scope?, 168): String(localized: "\(scope), this week", bundle: .module)
        case let (scope?, hours?) where hours > 24 && hours % 24 == 0: String(localized: "\(scope), last \(hours / 24) days", bundle: .module)
        case let (scope?, hours?): String(localized: "\(scope), last \(hours) hours", bundle: .module)
        }
    }

    public var spoken: String {
        let name = description
        return String(localized: "\(name): \(used)% used", bundle: .module)
    }

    public static func nearest(of limits: [Self]) -> Self? {
        let now = Date.now
        return limits.lazy.filter { ($0.resetsAt ?? .distantFuture) > now }.max { ($0.level, $0.used) < ($1.level, $1.used) }
    }
}

public enum UsageLevel: String, Decodable, Comparable, Sendable {
    case normal, near, reached

    private var rank: Int {
        switch self {
        case .normal: 0
        case .near: 1
        case .reached: 2
        }
    }

    public static func < (lhs: Self, rhs: Self) -> Bool {
        lhs.rank < rhs.rank
    }
}

/// What starts next with an agent, as the person chose it on that computer, and what else they can choose. The engine
/// keeps the choice and drops what the agent does not offer any more.
@MainActor
public struct LaunchPlan {
    public let info: AgentInfo?
    public let pick: AgentPick?

    public init(launcher: LauncherState, agent: String? = nil) {
        info = launcher.agent(agent ?? launcher.choice.agent)
        pick = info.map { launcher.choice.pick($0.agent) }
    }

    public var models: AgentModels? {
        info?.models
    }

    public func usage(of account: AgentAccount?) -> UsageLimit? {
        account?.usage?.headline(for: pick?.model)
    }

    public var account: AgentAccount? {
        info?.accounts.first { $0.name == pick?.account }
    }

    public var model: AgentModel? {
        models?.models.first { $0.id == pick?.model }
    }

    public var listsModels: Bool {
        models?.models.isEmpty != true
    }

    public var efforts: [AgentEffort] {
        models?.efforts(for: pick?.model) ?? []
    }

    public var contexts: [ModelContext] {
        models?.contexts(for: pick?.model) ?? []
    }

    public var context: ModelContext? {
        contexts.first { $0.id == pick?.context }
    }

    public var permissions: AgentPermissions {
        pick?.permissions ?? info?.defaultPermissions ?? .ask
    }

    public var output: AgentOutput {
        pick?.output ?? info?.defaultOutput ?? .standard
    }

    public var outputs: [AgentOutput] {
        guard let info, !(chat && info.ownChat) else { return [] }
        return info.outputs
    }

    public var fast: Bool {
        pick?.fast == true
    }

    public var chat: Bool {
        pick?.chat == true && info?.chat == true
    }

    public var offersBothViews: Bool {
        info?.installed == true && info?.chat == true && info?.ownChat == true
    }

    /// What `session.create` takes of the choice that shows. An empty word asks for the agent's own default.
    public var start: JSONValue? {
        guard let info, info.installed, let pick else { return nil }
        return [
            "agent": .string(info.agent), "account": pick.account.map(JSONValue.string), "model": .string(pick.model ?? ""),
            "effort": .string(pick.effort ?? ""), "context": .string(pick.context ?? ""), "permissions": .string(permissions.rawValue),
            "output": info.outputs.isEmpty ? nil : .string(output.rawValue), "fast": .bool(fast), "chat": info.chat ? .bool(chat) : nil,
        ]
    }
}
