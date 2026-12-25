/// The terminal that a surface shows, and Ghostty's settings for it.
public struct TerminalSurfaceOptions: Sendable {
    public let session: InMemoryTerminalSession
    public let configuration: TerminalConfiguration

    public init(session: InMemoryTerminalSession, configuration: TerminalConfiguration = TerminalConfiguration()) {
        self.session = session
        self.configuration = configuration
    }
}
