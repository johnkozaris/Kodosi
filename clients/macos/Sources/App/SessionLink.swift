import Foundation

enum SessionLink {
    /// The session that a `kodosi://session/<id>` link names.
    static func session(in url: URL) -> String? {
        guard url.scheme?.lowercased() == "kodosi", url.host == "session",
              url.user == nil, url.password == nil, url.port == nil,
              url.query == nil, url.fragment == nil
        else { return nil }
        let parts = url.pathComponents.filter { $0 != "/" }
        guard parts.count == 1, let id = UUID(uuidString: parts[0]),
              id.uuidString.lowercased() == parts[0].lowercased()
        else { return nil }
        return id.uuidString.lowercased()
    }
}
