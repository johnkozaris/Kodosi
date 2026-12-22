import Foundation

public struct BrowserHistory: Equatable, Sendable {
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

    private var pages: [Page] = []

    public init() {}

    public mutating func removeLocal(account: String?) {
        pages.removeAll { $0.profile == nil || $0.profile == .local(account: account) }
    }

    public mutating func visit(_ address: String, title: String, in profile: Profile) {
        guard Self.kept(address) else { return }
        let existing = pages.firstIndex { $0.profile == profile && $0.address == address }
        var page = existing.map { pages.remove(at: $0) }
            ?? Page(profile: profile, address: address, title: title, visits: 0, last: .now)
        page.visits += 1
        page.last = .now
        if !title.isEmpty {
            page.title = title
        }
        pages.insert(page, at: 0)
        if pages.count > Self.most {
            pages.removeLast(pages.count - Self.most)
        }
    }

    public mutating func name(_ address: String, title: String, in profile: Profile) {
        guard !title.isEmpty, let index = pages.firstIndex(where: { $0.profile == profile && $0.address == address }) else { return }
        pages[index].title = title
    }

    public func matches(_ typed: String, in profile: Profile) -> [Page] {
        let start = Self.bare(typed.trimmingCharacters(in: .whitespaces))
        let words = start.split(whereSeparator: \.isWhitespace)
        guard !words.isEmpty else { return [] }
        return pages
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

    private static func kept(_ address: String) -> Bool {
        address.hasPrefix("https://") || address.hasPrefix("http://")
    }
}

extension BrowserHistory: Codable {
    public init(from decoder: any Decoder) throws {
        pages = try decoder.singleValueContainer().decode([Page].self)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(pages)
    }
}

extension BrowserHistory: RawRepresentable {
    // swiftformat:disable:next redundantEquatable
    public static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.pages == rhs.pages
    }

    public init?(rawValue: String) {
        guard let history = try? JSONDecoder().decode(Self.self, from: Data(rawValue.utf8)) else { return nil }
        self = history
    }

    public var rawValue: String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        return (try? encoder.encode(self)).flatMap { String(data: $0, encoding: .utf8) } ?? "[]"
    }
}
