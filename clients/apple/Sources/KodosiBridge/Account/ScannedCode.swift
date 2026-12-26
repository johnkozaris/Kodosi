import KodosiKit

/// What a text is for that a camera read or a link carried. The engine knows what each one looks like.
public enum ScannedCode: Sendable {
    case invite, join, approve

    public init?(_ text: String) {
        var text = text
        switch text.withUTF8({ kodosi_scanned($0.baseAddress, UInt($0.count)) }) {
        case KODOSI_SCANNED_INVITE: self = .invite
        case KODOSI_SCANNED_JOIN: self = .join
        case KODOSI_SCANNED_APPROVE: self = .approve
        default: return nil
        }
    }
}
