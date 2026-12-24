import QtQml
import Kodosi.Models 1.0 as Models

/// How the launcher writes the folders of a computer.
QtObject {
    required property var launcher
    required property string computer
    readonly property string home: Models.DesktopSettings.homeDirectory
    readonly property var places: launcher.places

    /// Two paths with the same key are the same folder of this computer.
    function key(path: string): string {
        const clean = slashed(path)
        return Qt.platform.os === "windows" ? clean.toLowerCase() : clean
    }
    function slashed(path: string): string {
        return path ? path.replace(/\\/g, "/").replace(/\/+$/, "") : ""
    }
    function tilde(path: string): string {
        if (!slashed(home))
            return path
        return key(path) === key(home) ? "~"
            : key(path).startsWith(key(home) + "/") ? "~" + slashed(path).slice(slashed(home).length) : path
    }
    /// The whole path, with ~ for the home folder of its computer.
    function shown(path: string): string {
        if (computer.length === 0)
            return tilde(path)
        const base = places.home || ""
        const separator = base.indexOf("\\") >= 0 ? "\\" : "/"
        const prefix = base.endsWith(separator) ? base : base + separator
        return !path || path === base ? "~" : base.length > 0 && path.startsWith(prefix) ? "~" + separator + path.slice(prefix.length) : path
    }
    function name(path: string): string {
        return path && path === places.home ? qsTr("Home") : shown(path) === "~" ? "~" : Models.Sessions.folderName(path)
    }
}
