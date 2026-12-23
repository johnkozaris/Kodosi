/// What an app has on its screen, as the runtime hears it.
public struct ScreenReport: Equatable, Sendable {
    public var sessionIds: [String]
    /// The conversation with Dosi.
    public var dosi: Bool
    /// The project whose conversation shows down to its end.
    public var project: String?
    /// The person has this app before them.
    public var watching: Bool
    public var onScreen: Bool

    public init(sessionIds: [String] = [], dosi: Bool = false, project: String? = nil, watching: Bool = false, onScreen: Bool = true) {
        self.sessionIds = sessionIds
        self.dosi = dosi
        self.project = project
        self.watching = watching
        self.onScreen = onScreen
    }
}
