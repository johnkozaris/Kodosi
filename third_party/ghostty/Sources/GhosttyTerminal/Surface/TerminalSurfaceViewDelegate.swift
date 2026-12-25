import Foundation
import GhosttyKit

#if os(macOS)
public typealias TerminalFiles = [URL]
#elseif os(iOS)
public typealias TerminalFiles = [NSItemProvider]
#endif

public enum TerminalOpenURLKind: Sendable {
    case unknown
    case text
    case html

    init(_ raw: ghostty_action_open_url_kind_e) {
        switch raw {
        case GHOSTTY_ACTION_OPEN_URL_KIND_TEXT: self = .text
        case GHOSTTY_ACTION_OPEN_URL_KIND_HTML: self = .html
        default: self = .unknown
        }
    }
}

/// What a terminal's view tells its owner.
@MainActor
public protocol TerminalSurfaceViewDelegate: AnyObject {
    func terminalDidAttachSurface()
    func terminalDidResize(_ size: TerminalGridMetrics)
    func terminalDidRequestOpenURL(_ url: String, kind: TerminalOpenURLKind)
    func terminalDidRequestClipboardRead(_ answer: @escaping @MainActor (Bool) -> Void)
    func terminalDidPasteFiles(_ files: TerminalFiles)
    func terminalDidPastePicture(_ picture: Data)
}
