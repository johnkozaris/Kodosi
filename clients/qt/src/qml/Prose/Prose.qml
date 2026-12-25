pragma Singleton

import Kodosi 1.0
import QtQuick

QtObject {
    function styled(html: string, look: Look): string {
        return html.replace(/<a href=/g, "<a style=\"color:" + look.accentStrong + ";text-decoration:none\" href=")
            .replace(/<code>/g, "<code style=\"font-family:monospace;background-color:rgba(" + Math.round(look.ink.r * 255) + ","
                + Math.round(look.ink.g * 255) + "," + Math.round(look.ink.b * 255) + ",0.08)\">")
    }
    /// What someone calls this day.
    function day(date: date): string {
        const start = value => new Date(value.getFullYear(), value.getMonth(), value.getDate()).getTime()
        const days = Math.round((start(new Date()) - start(date)) / 86400000)
        return days === 0 ? qsTranslate("DayDivider", "Today") : days === 1 ? qsTranslate("DayDivider", "Yesterday")
            : date.toLocaleDateString(Qt.locale(), qsTranslate("DayDivider", "d MMMM"))
    }
    function escaped(text: string): string {
        return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;")
    }
}
