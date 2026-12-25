import Foundation
import Synchronization

/// What a terminal's surface does and how large it is, as lines for whoever asks.
public enum TerminalDebugLog {
    enum Kind: String {
        case lifecycle, metrics
    }

    private static let sink = Mutex<(@Sendable (String) -> Void)?>(nil)

    public static func enable(_ sink: @escaping @Sendable (String) -> Void) {
        self.sink.withLock { $0 = sink }
    }

    static func log(_ kind: Kind, _ message: @autoclosure () -> String) {
        guard let sink = sink.withLock({ $0 }) else { return }
        let time = String(format: "%.3f", Date().timeIntervalSince1970)
        sink("[GhosttyTerminal][\(time)][\(kind.rawValue)] \(message())")
    }
}

extension TerminalGridMetrics {
    var debugSummary: String {
        "cols=\(columns) rows=\(rows) pixels=\(widthPixels)x\(heightPixels) cell=\(cellWidthPixels)x\(cellHeightPixels)"
    }
}

extension TerminalViewportMetrics {
    var debugSummary: String {
        "\(surfaceSize.debugSummary) scale=\(String(format: "%.2f", scale))"
    }
}
