import Foundation

/// Follows the links of one session, wherever a person clicks them: in its terminal, in its chat or on its canvas.
@MainActor
public struct SessionLinks {
    /// The computer of the session, when it is not this one.
    private let otherComputer: String?
    /// Shows a file of the session's computer on the canvas.
    private let show: ((String) -> Void)?

    public init(otherComputer: String?, show: ((String) -> Void)? = nil) {
        self.otherComputer = otherComputer
        self.show = show
    }

    public func follow(_ link: String, from origin: ClickedLink.Origin, in window: ClickedLink.Window? = nil) {
        let clicked = ClickedLink(link, otherComputer: otherComputer)
        switch clicked.decision {
        case let .open(target): ExternalOpen.open(target)
        case .show where show != nil: show?(link)
        case .show, .ask, .refuse: clicked.review(from: origin, in: window)
        }
    }
}
