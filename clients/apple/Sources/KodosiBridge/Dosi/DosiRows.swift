import Foundation

/// A line of the conversation with Dosi, as the runtime laid it out. It names its items by their ID.
public struct DosiRowPlan: Decodable, Equatable, Sendable {
    public enum Kind: String, Decodable, Sendable {
        case item, work, file, footer
    }

    public struct Work: Decodable, Equatable, Sendable {
        public let failed: Int
        public let running: Bool
        public let summary: String?
        public let seconds: Int
        public let marks: [String]
        public let touched: [String]
        public let edits: [String]
    }

    /// Where Dosi's canvas shows now what a step put there.
    public struct Place: Decodable, Equatable, Sendable {
        public let item: String
        public let session: String
        public let key: String
        /// The name of a file.
        public let name: String?
    }

    public let kind: Kind
    public let items: [String]
    /// The first item of the turn that begins here.
    public let start: String?
    public let work: Work?
    /// Dosi's canvas on the computer of this line.
    public let canvas: String?
    @OrEmpty private var places: [Place]

    public func place(of item: DosiItem) -> Place? {
        places.first { $0.item == item.id }
    }
}
