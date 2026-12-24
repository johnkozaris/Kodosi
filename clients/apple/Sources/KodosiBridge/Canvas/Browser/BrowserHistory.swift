import Foundation

public struct BrowserHistory: KeptAsText, Sendable {
    public static let storageKey = "browserHistory"
    private static let most = 300
    private static let mostMatches = 6

    public enum Profile: Codable, Equatable, Sendable {
        case local(account: String?)
        case remote(account: String?, computer: String)
        case shared(account: String?, session: String)
    }

    public struct Page: Codable, Equatable, Identifiable, Sendable {
        // Unscoped records cannot safely be attributed to the next signed-in person.
        fileprivate let profile: Profile?
        public let address: String
        public var title: String
        public var visits: Int
        public var last: Date

        public var id: String {
            address
        }
    }

    public private(set) var kept: [Page] = []

    public init() {}

    public init(kept: [Page]) {
        self.kept = kept
    }

    public mutating func removeLocal(account: String?) {
        kept.removeAll { $0.profile == nil || $0.profile == .local(account: account) }
    }

    public mutating func visit(_ address: String, title: String, in profile: Profile) {
        guard Self.isWeb(address) else { return }
        let existing = kept.firstIndex { $0.profile == profile && $0.address == address }
        var page = existing.map { kept.remove(at: $0) }
            ?? Page(profile: profile, address: address, title: title, visits: 0, last: .now)
        page.visits += 1
        page.last = .now
        if !title.isEmpty {
            page.title = title
        }
        kept.insert(page, at: 0)
        if kept.count > Self.most {
            kept.removeLast(kept.count - Self.most)
        }
    }

    public mutating func name(_ address: String, title: String, in profile: Profile) {
        guard !title.isEmpty, let index = kept.firstIndex(where: { $0.profile == profile && $0.address == address }) else { return }
        kept[index].title = title
    }

    public func matches(_ typed: String, in profile: Profile) -> [Page] {
        let start = Self.bare(typed.trimmingCharacters(in: .whitespaces))
        let words = start.split(whereSeparator: \.isWhitespace)
        guard !words.isEmpty else { return [] }
        return kept
            .filter { page in
                guard page.profile == profile else { return false }
                let text = Self.bare(page.address) + " " + page.title.lowercased()
                return words.allSatisfy { text.contains($0) }
            }
            .map { page in (page: page, starts: Self.bare(page.address).hasPrefix(start)) }
            .sorted { left, right in
                if left.starts != right.starts {
                    return left.starts
                }
                if left.page.visits != right.page.visits {
                    return left.page.visits > right.page.visits
                }
                return left.page.last > right.page.last
            }
            .prefix(Self.mostMatches)
            .map(\.page)
    }

    public static func bare(_ address: String) -> String {
        var bare = address.lowercased()
        for prefix in ["https://", "http://", "www."] where bare.hasPrefix(prefix) {
            bare.removeFirst(prefix.count)
        }
        return bare
    }

    private static func isWeb(_ address: String) -> Bool {
        address.hasPrefix("https://") || address.hasPrefix("http://")
    }
}
