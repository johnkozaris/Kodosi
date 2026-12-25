import Foundation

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
