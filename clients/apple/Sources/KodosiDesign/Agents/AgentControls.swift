import KodosiBridge

public extension RuntimeSession {
    /// Its agent takes changes while it runs, and the person may make them.
    var changesAgent: Bool {
        canControl && programLive != nil
    }
}

/// What the agent of a session uses, and what a person can change of it while it runs.
@MainActor
public struct AgentControls {
    public let session: RuntimeSession
    public let live: AgentLive
    /// The programs of the session's computer, unless it is somebody else's.
    public let launcher: LauncherState?

    public init?(_ session: RuntimeSession, launcher: LauncherState?) {
        guard session.canControl, let live = session.programLive else { return nil }
        self.session = session
        self.live = live
        self.launcher = launcher
    }

    public var agent: AgentKind {
        session.agent
    }

    /// The changes that wait for the end of the turn.
    public var pending: AgentSettings {
        session.programPending ?? AgentSettings()
    }

    public var current: AgentSettings {
        (session.programSettings ?? AgentSettings()).applying(pending)
    }

    public var models: AgentModels? {
        launcher?.models[agent.rawValue]
    }

    public var modelName: String? {
        current.model.map { id in models?.models.first { $0.id == id }?.label ?? id }
    }

    public var efforts: [AgentOption] {
        models?.efforts(for: current.model) ?? []
    }

    public var contexts: [ModelContext] {
        models?.contexts(for: current.model) ?? []
    }

    public var context: ModelContext? {
        contexts.first { $0.id == current.context }
    }

    public var changesModel: Bool {
        launcher != nil && (live.model || live.effort || live.context)
    }

    public var changesAnything: Bool {
        changesModel || live.fast || !live.permissions.isEmpty
    }

    public func loadModels(ask: Bool = false) async {
        await launcher?.loadModels(agent.rawValue, ask: ask)
    }
}
