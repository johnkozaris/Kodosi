import Foundation
import KodosiBridge
import KodosiTerminal

/// What the runtime tells a terminal's view beside its output.
enum TerminalControl: Decodable {
    case closed(reason: String?)
    case size(TerminalViewport)
    case resize(request: String, accepted: Bool, reason: String?)
    case other

    private enum Key: String, CodingKey {
        case type, reason, requestId, cols, rows, cellWidthPixels, cellHeightPixels
    }

    init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        func request() throws -> String { try fields.decode(String.self, forKey: .requestId) }
        func reason() throws -> String? { try fields.decodeIfPresent(String.self, forKey: .reason) }
        switch try fields.decode(String.self, forKey: .type) {
        case "term.closed": self = try .closed(reason: reason())
        case "term.resize":
            self = try .size(TerminalViewport(
                columns: fields.decode(UInt16.self, forKey: .cols), rows: fields.decode(UInt16.self, forKey: .rows),
                cellWidthPixels: fields.decode(UInt32.self, forKey: .cellWidthPixels),
                cellHeightPixels: fields.decode(UInt32.self, forKey: .cellHeightPixels),
            ))
        case "term.resizeApplied": self = try .resize(request: request(), accepted: true, reason: nil)
        case "term.resizeRejected": self = try .resize(request: request(), accepted: false, reason: reason())
        default: self = .other
        }
    }
}

public extension TerminalViewport {
    /// As the runtime takes it.
    var fields: [String: JSONValue] {
        [
            "cols": .uint(UInt64(columns)), "rows": .uint(UInt64(rows)),
            "cellWidthPixels": .uint(UInt64(cellWidthPixels)), "cellHeightPixels": .uint(UInt64(cellHeightPixels)),
        ]
    }
}
