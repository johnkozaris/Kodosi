import Foundation
import KodosiBridge
import KodosiKit
import KodosiTerminal

enum TerminalAppearance {
    enum TextSize: String, CaseIterable {
        case smaller
        case standard
        case larger

        static let storageKey = "terminal.textSize"

        var points: Float {
            let usual: Float = ThisDevice.isPad ? 14 : 12
            return switch self {
            case .smaller: usual - 2
            case .standard: usual
            case .larger: usual + 2
            }
        }
    }

    static let fontFamily = "JetBrains Mono"

    static var textSize: TextSize {
        TextSize(rawValue: UserDefaults.standard.string(forKey: TextSize.storageKey) ?? "") ?? .standard
    }

    static func style(look: TerminalLook) -> TerminalStyle {
        TerminalStyle(
            fontFamily: fontFamily,
            fontSize: textSize.points,
            lineHeight: 1.1,
            cursorStyle: .block,
            cursorBlink: false,
            colors: kodosi_terminal_colors(look == .light),
            scrollbackBytes: kodosi_terminal_scrollback_bytes(5000),
        )
    }
}
