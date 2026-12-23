import Foundation

/// What `session.create` takes.
public struct SessionStart: Equatable, Sendable {
    public var name: String?
    public var directory: String?
    public var computer: String?
    public var projectId: String?
    public var command: String?
    public var agent: AgentStart?
    public var like: String?
    public var prompt: String?
    public var branch: String?
    public var worktrees: String?
    public var size: JSONValue?
    public var resume: JSONValue?

    public init(
        name: String? = nil, directory: String? = nil, computer: String? = nil, projectId: String? = nil, command: String? = nil,
        agent: AgentStart? = nil, like: String? = nil, prompt: String? = nil, branch: String? = nil, worktrees: String? = nil,
        size: JSONValue? = nil, resume: JSONValue? = nil,
    ) {
        self.name = name
        self.directory = directory
        self.computer = computer
        self.projectId = projectId
        self.command = command
        self.agent = agent
        self.like = like
        self.prompt = prompt
        self.branch = branch
        self.worktrees = worktrees
        self.size = size
        self.resume = resume
    }

    public var json: JSONValue {
        [
            "name": name.map(JSONValue.string), "projectId": projectId.map(JSONValue.string), "workingDir": directory.map(JSONValue.string),
            "computer": computer.map(JSONValue.string), "command": command.map(JSONValue.string), "like": like.map(JSONValue.string),
            "prompt": prompt.map(JSONValue.string), "branch": branch.map(JSONValue.string), "worktrees": worktrees.map(JSONValue.string),
            "agent": agent?.json, "size": size, "resume": resume,
        ]
    }
}
