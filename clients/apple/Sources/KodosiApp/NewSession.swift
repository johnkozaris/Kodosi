import Foundation
import KodosiBridge
import Observation

/// A session that the person is about to start: its computer, folder, project, agent and first words. The words stay
/// with the computer that they were written for, and a late answer never takes a newer draft.
@MainActor
@Observable
public final class NewSession: Identifiable {
    public enum Place: Hashable {
        case here
        case computer(String)

        public init(_ computer: String?) {
            self = computer.map(Place.computer) ?? .here
        }

        public var computer: String? {
            if case let .computer(id) = self { id } else { nil }
        }
    }

    private struct Draft: Equatable {
        /// Nil until the person chose a computer, or wrote something for the one that they saw.
        var place: Place?
        var folders: [Place: String] = [:]
        var prompt = ""
        var command = ""
    }

    private var draft = Draft()
    private var launch: UUID?
    public private(set) var failure: String?
    /// The project that the session is for. It is chosen anew each time.
    public var project: String?
    /// The session opens as a chat, for something that only a chat takes.
    public let chatOnly: Bool
    @ObservationIgnored private unowned let app: AppCore

    public init(_ app: AppCore, computer: String? = nil, folder: String? = nil, project: String? = nil, chatOnly: Bool = false) {
        self.app = app
        self.chatOnly = chatOnly
        self.project = project
        if let computer {
            draft.place = .computer(computer)
            draft.folders[.computer(computer)] = folder
        }
    }

    public var place: Place? {
        draft.place ?? app.preferredPlace
    }

    /// False while the chosen computer is away. The draft waits for it.
    public var available: Bool {
        guard let place else { return false }
        return place == .here || app.account.computers.contains { $0.deviceId == place.computer }
    }

    /// The programs of the chosen computer.
    public var launcher: LauncherState {
        app.launcher(for: place?.computer)
    }

    public var agent: AgentInfo? {
        guard let info = launcher.agent(launcher.choice.agent), info.installed || app.installsAgents, !chatOnly || info.chat else { return nil }
        return info
    }

    public var plan: LaunchPlan {
        LaunchPlan(launcher: launcher, agent: agent?.agent)
    }

    public var folder: String? {
        guard let place else { return nil }
        return draft.folders[place] ?? (place == .here ? app.localFolder : launcher.places?.recent.first)
    }

    public var chosenFolder: String? {
        place.flatMap { draft.folders[$0] }
    }

    public var prompt: String {
        get { draft.prompt }
        set {
            stay()
            draft.prompt = newValue
        }
    }

    public var command: String {
        get { draft.command }
        set {
            stay()
            draft.command = newValue
        }
    }

    public var starting: Bool {
        launch != nil
    }

    public var ready: Bool {
        guard !starting, available, project.map({ app.projects.project($0) != nil }) ?? true else { return false }
        return agent.map { !$0.installed || plan.start != nil } ?? !chatOnly
    }

    public func choose(_ place: Place) {
        draft.place = place
        app.lastComputer = place.computer
    }

    /// `launcher` is the computer that the folder is on.
    public func choose(folder: String, on launcher: LauncherState) {
        guard launcher === self.launcher, let place else { return }
        stay()
        draft.folders[place] = folder
    }

    public func choose(_ change: AgentChoiceChange) {
        guard available else { return }
        stay()
        launcher.choose(change)
    }

    public func choose(_ change: (inout AgentPick) -> Void) {
        guard var pick = plan.shown else { return }
        change(&pick)
        choose(.pick(pick))
    }

    /// Keeps the computer that the person sees, whatever comes or goes.
    public func stay() {
        if draft.place == nil { draft.place = place }
    }

    /// Lets a computer go that is away and has nothing written for it.
    public func settle() {
        if !available, let place, draft.prompt.isEmpty, draft.command.isEmpty, draft.folders[place] == nil { draft.place = nil }
    }

    /// The person left, with their words kept. A session that starts later shows in the list only.
    public func leave() {
        launch = nil
        failure = nil
        project = nil
    }

    public func reset() {
        draft = Draft()
        leave()
    }

    /// Starts the session. The answer is nil when it did not start, or when the person did something else meanwhile.
    public func start() async -> String? {
        guard ready, let place else { return nil }
        let (launcher, agent, sent) = (launcher, agent, draft)
        let choice = launcher.choice
        let words = (agent == nil ? sent.command : sent.prompt).trimmingCharacters(in: .whitespacesAndNewlines)
        let written = words.isEmpty || chatOnly ? nil : words
        var start = agent.flatMap { LaunchPlan(launcher: launcher, agent: $0.agent).start }
        if chatOnly { start?["chat"] = true }
        let attempt = UUID()
        launch = attempt
        failure = nil
        defer { if launch == attempt { launch = nil } }
        do {
            let started = try await app.start(SessionStart(
                directory: folder, computer: place.computer, projectId: project,
                command: agent == nil ? written : start == nil ? agent?.install : nil, agent: start, prompt: start == nil ? nil : written,
            ))
            guard draft == sent, launcher.choice == choice else { return nil }
            // An agent that is only being installed has not had the words.
            if start != nil { draft.prompt = "" } else if agent == nil { draft.command = "" }
            if start != nil || agent == nil, draft.prompt.isEmpty, draft.command.isEmpty { draft = Draft() }
            guard launch == attempt else { return nil }
            project = nil
            return started
        } catch is CancellationError, RuntimeError.declined {
            return nil
        } catch {
            guard launch == attempt else { return nil }
            failure = error.localizedDescription
            await launcher.refresh(force: true)
            return nil
        }
    }
}
