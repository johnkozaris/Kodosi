import Foundation

/// A value that the app's settings keep as JSON.
public protocol KeptAsText: RawRepresentable, Equatable where RawValue == String {
    associatedtype Kept: Codable, Equatable
    var kept: Kept { get }
    init(kept: Kept)
}

public extension KeptAsText {
    /// The one of `RawRepresentable` would write both as text first.
    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.kept == rhs.kept
    }

    init?(rawValue: String) {
        guard let kept = try? JSONDecoder().decode(Kept.self, from: Data(rawValue.utf8)) else { return nil }
        self.init(kept: kept)
    }

    var rawValue: String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        return (try? encoder.encode(kept)).map { String(decoding: $0, as: UTF8.self) } ?? ""
    }
}
