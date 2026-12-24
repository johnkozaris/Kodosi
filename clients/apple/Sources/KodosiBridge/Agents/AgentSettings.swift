import Foundation

public struct AgentSettings: Decodable, Equatable, Sendable {
    public var model: String?
    public var effort: String?
    public var context: String?
    public var permissions: AgentPermissions?
    public var output: AgentOutput?
    public var fast: Bool?

    public init(model: String? = nil, effort: String? = nil, context: String? = nil, permissions: AgentPermissions? = nil, output: AgentOutput? = nil, fast: Bool? = nil) {
        self.model = model
        self.effort = effort
        self.context = context
        self.permissions = permissions
        self.output = output
        self.fast = fast
    }

    public func applying(_ pending: AgentSettings) -> AgentSettings {
        let sameModel = pending.model == nil
        return AgentSettings(
            model: pending.model ?? model,
            effort: pending.effort ?? (sameModel ? effort : nil),
            context: pending.context ?? (sameModel ? context : nil),
            permissions: pending.permissions ?? permissions,
            output: pending.output ?? output,
            fast: pending.fast ?? fast,
        )
    }

    public var json: JSONValue {
        [
            "model": model.map(JSONValue.string), "effort": effort.map(JSONValue.string), "context": context.map(JSONValue.string),
            "permissions": permissions.map { .string($0.rawValue) }, "output": output.map { .string($0.rawValue) },
            "fast": fast.map(JSONValue.bool),
        ]
    }
}

public struct AgentLive: Decodable, Equatable, Sendable {
    public let model: Bool
    public let effort: Bool
    public let context: Bool
    public let fast: Bool
    public let permissions: [AgentPermissions]
    public let keeps: Bool
}
