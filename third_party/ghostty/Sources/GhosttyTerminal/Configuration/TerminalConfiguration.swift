/// Ghostty's own settings, one `key = value` line each. Of a key that stands there twice, the last line counts.
public struct TerminalConfiguration: Sendable, Hashable {
    private struct Line: Sendable, Hashable {
        let key: String
        let value: String
    }

    #if os(macOS)
        public static let dotsPerInch = 72.0
    #else
        public static let dotsPerInch = 96.0
    #endif

    private var lines: [Line] = []

    public init() {}

    public init(_ write: (inout TerminalConfiguration) -> Void) {
        write(&self)
    }

    public mutating func set(_ key: String, _ value: some CustomStringConvertible) {
        lines.append(Line(key: key, value: value.description))
    }

    var isEmpty: Bool {
        lines.isEmpty
    }

    var rendered: String {
        lines.map { "\($0.key) = \($0.value)" }.joined(separator: "\n")
    }

    /// The empty edge around the text, in points. Ghostty's own is 2.
    var padding: (x: Int, y: Int) {
        func points(_ key: String) -> Int {
            lines.last { $0.key == key }.flatMap { Int($0.value) } ?? 2
        }
        return (points("window-padding-x"), points("window-padding-y"))
    }
}
