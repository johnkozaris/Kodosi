import Foundation

public struct ChatDraftFile: Identifiable, Equatable, Sendable {
    public let id = UUID()
    public let url: URL
    public let bytes: Int
    let copied: Bool

    public var name: String {
        url.lastPathComponent
    }

    public static func == (left: Self, right: Self) -> Bool {
        left.id == right.id
    }

    static func discard(_ files: [ChatDraftFile]) {
        FileCopy.remove(files.filter(\.copied).map(\.url))
    }
}
