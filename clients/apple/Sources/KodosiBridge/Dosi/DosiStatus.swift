/// What Dosi's face shows. An app itself says when Dosi listens, while the person writes or speaks.
public enum DosiMood: String, Decodable, Hashable, Sendable {
    case off, resting, asking, stuck, stopping, thinking, talking, reading, working, listening
}

/// How Dosi is, as the runtime tells it.
public struct DosiStatus: Decodable, Equatable, Sendable {
    public enum State: String, Decodable, Sendable {
        case idle, working, stopping, connecting, unavailable, off
    }

    public private(set) var state = State.connecting
    /// The turn that runs.
    public private(set) var turn: String?
    /// The other computer on which Dosi works.
    public private(set) var workingOn: String?
    /// Dosi works on this computer. Quitting Kodosi here would stop it.
    public private(set) var worksHere = false
    public private(set) var mood = DosiMood.resting
    /// A few words for the place beside Dosi's face or name.
    public private(set) var line = ""
    /// Dosi works, and nothing of what it says or does shows yet.
    public private(set) var pending = false
    /// How many questions wait for the person.
    public private(set) var questions = 0
    /// What the person asked for on this device is there, and they did not look yet.
    public private(set) var news = false
    public private(set) var takesMessages = false
    /// The computer on which Dosi answers this phone.
    public internal(set) var computer: DosiComputer?

    public var on: Bool {
        state != .off
    }

    public var busy: Bool {
        state == .working || state == .stopping
    }
}
