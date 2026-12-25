import KodosiBridge
import KodosiKit
import KodosiTerminal

extension TerminalStyle {
    init(settings: DesktopSettings.TerminalSettings, look: TerminalLook) {
        self.init(
            fontFamily: settings.fontFamily,
            fontSize: Float(settings.fontSize),
            lineHeight: settings.lineHeight,
            cursorStyle: settings.cursorStyle,
            cursorBlink: settings.cursorBlink,
            colors: kodosi_terminal_colors(look == .light),
            scrollbackBytes: kodosi_terminal_scrollback_bytes(UInt(settings.scrollbackLines)),
        )
    }
}
