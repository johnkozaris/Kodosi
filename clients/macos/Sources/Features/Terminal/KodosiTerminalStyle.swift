import KodosiBridge
import KodosiTerminal
import KodosiTerminalSessions

enum KodosiTerminalStyle {
    static func make(settings: DesktopSettings.TerminalSettings, look: TerminalLook) -> TerminalStyle {
        TerminalStyle(
            fontFamily: settings.fontFamily,
            fontSize: Float(settings.fontSize),
            lineHeightAdjustment: Int(((settings.lineHeight - 1) * 100).rounded()),
            cursorStyle: settings.cursorStyle,
            cursorBlink: settings.cursorBlink,
            scrollback: TerminalScrollbackBudget(lines: settings.scrollbackLines),
            paddingX: 4,
            paddingY: 4,
            minimumContrast: look.minimumContrast,
            palette: look.palette,
        )
    }
}
