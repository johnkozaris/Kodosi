import KodosiBridge

/// What a person can see of a canvas now. Another one can show them something new.
public struct CanvasSight: Equatable, Sendable {
    public let session: String
    public let canvas: Canvas?
    /// The canvas shows, and not only its key.
    public let open: Bool
    /// Something new opens it.
    public let opens: Bool

    public init(session: String, canvas: Canvas?, open: Bool, opens: Bool = false) {
        self.session = session
        self.canvas = canvas
        self.open = open
        self.opens = opens
    }
}

public extension AppCore {
    /// What came to a canvas since the person last looked: it opened by itself, or its key has something to offer.
    func news(in sight: CanvasSight) -> (revealed: Bool, arrived: CanvasShown?) {
        guard let session = sessions.session(sight.session) ?? dosi.canvases.first(where: { $0.id == sight.session }) else { return (false, nil) }
        return canvas.follow(session, open: sight.open, opens: sight.opens)
    }
}
