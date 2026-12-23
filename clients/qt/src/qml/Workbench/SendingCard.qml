pragma ComponentBehavior: Bound
pragma Translator: "SessionTile"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// A picture or a file on its way to the computer of a session.
Capsule {
    id: root

    required property string sessionId
    required property var session
    readonly property var file: root.session.kind === "remote" ? Models.Sessions.sending[root.sessionId] || null : null
    /// The last one, which the card still names while it fades.
    property var last: null
    readonly property string host: root.session.hostLabel || ""
    readonly property bool arrived: !!last && last.arrived
    readonly property string label: last && last.name
        ? (arrived ? qsTr("%1 sent to %2").arg(last.name, host) : qsTr("Sending %1 to %2").arg(last.name, host))
        : (arrived ? qsTr("Picture sent to %1").arg(host) : qsTr("Sending picture to %1").arg(host))
    readonly property string percent: last ? qsTr("%1%").arg(Math.round(last.fraction * 100)) : ""

    shown: file !== null
    Accessible.name: last && !arrived ? label + " " + percent : label

    onFileChanged: if (file) last = file

    ProgressRing {
        progress: root.arrived ? 1 : root.last ? root.last.fraction : 0
        track: KodosiTheme.alpha(root.look.ink, 0.22)
    }
    Footnote {
        Layout.fillWidth: true
        text: root.label
        color: root.look.ink
        elide: Text.ElideMiddle
    }
    RollingText {
        visible: !!root.last && !root.arrived
        text: root.percent
        color: root.look.inkMuted
        font.pixelSize: KodosiTheme.fontFootnote
    }
}
