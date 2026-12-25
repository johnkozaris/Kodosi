import Foundation

public struct PlanUsage: Decodable, Equatable, Sendable {
    public var limits: [UsageLimit]
    public var readAtMs: UInt64

    public func headline(for model: String?) -> UsageLimit? {
        UsageLimit.nearest(of: limits.filter { $0.model == nil || model == nil || $0.model == model })
    }

    public var stale: Bool {
        Date().timeIntervalSince1970 - Double(readAtMs) / 1000 > 60
    }
}

public struct UsageLimit: Decodable, Equatable, Identifiable, Sendable {
    public var minutes: Int?
    public var scope: String?
    public var model: String?
    public var used: Int
    public var level: UsageLevel
    public var resetsAtMs: UInt64?
    /// How long it counts, in short, such as "week".
    public var period: String
    /// The same with what it counts, such as "Opus · week".
    public var window: String
    /// All of it in words, such as "Opus, this week: 45% used".
    public var spoken: String

    public var id: String {
        window
    }

    public var resetsAt: Date? {
        resetsAtMs.map { Date(timeIntervalSince1970: Double($0) / 1000) }
    }

    public static func nearest(of limits: [Self]) -> Self? {
        let now = Date.now
        return limits.lazy.filter { ($0.resetsAt ?? .distantFuture) > now }.max { ($0.level, $0.used) < ($1.level, $1.used) }
    }
}

public enum UsageLevel: String, Decodable, Comparable, Sendable {
    case normal, near, reached

    private var rank: Int {
        switch self {
        case .normal: 0
        case .near: 1
        case .reached: 2
        }
    }

    public static func < (lhs: Self, rhs: Self) -> Bool {
        lhs.rank < rhs.rank
    }
}
