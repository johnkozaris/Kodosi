public struct CanvasAsk {
    public let title: String
    public let agent: AgentKind?
    public let send: (String?) -> Void

    public init(title: String, agent: AgentKind?, send: @escaping (String?) -> Void) {
        self.title = title
        self.agent = agent
        self.send = send
    }
}
