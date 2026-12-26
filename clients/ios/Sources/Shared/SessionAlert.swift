import Foundation

/// What a push says about a session. Its words come from the server as a key of the app's texts.
nonisolated struct SessionAlert: Equatable {
    let session: String
    let state: String

    init?(_ userInfo: [AnyHashable: Any]) {
        guard let fields = userInfo["kodosi"] as? [String: Any], let session = fields["terminal"] as? String,
              let state = fields["state"] as? String
        else { return nil }
        self.session = session
        self.state = state
    }
}
