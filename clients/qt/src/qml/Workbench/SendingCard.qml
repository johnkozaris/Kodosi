pragma ComponentBehavior: Bound
pragma Translator: "SessionTile"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// A picture or a file on its way to the computer of a session.
Item {
    id: root

    required property string sessionId
    required property var session
    required property Look look
    readonly property var file: root.session.kind === "remote" ? Models.Sessions.sending[root.sessionId] || null : null
    property var shown: null
    readonly property string host: root.session.hostLabel || ""
    readonly property bool arrived: !!shown && shown.arrived
    readonly property string label: shown && shown.name
        ? (arrived ? qsTr("%1 sent to %2").arg(shown.name, host) : qsTr("Sending %1 to %2").arg(shown.name, host))
        : (arrived ? qsTr("Picture sent to %1").arg(host) : qsTr("Sending picture to %1").arg(host))
    readonly property string percent: shown ? qsTr("%1%").arg(Math.round(shown.fraction * 100)) : ""

    implicitWidth: row.implicitWidth + 24
    height: KodosiTheme.scaled(34)
    opacity: file ? 1 : 0
    visible: opacity > 0
    Accessible.role: Accessible.StaticText
    Accessible.name: shown && !arrived ? label + " " + percent : label

    onFileChanged: if (file) shown = file
    Behavior on opacity { NumberAnimation { duration: KodosiTheme.reduceMotion ? 0 : KodosiTheme.motionFade } }

    Raised {
        anchors.fill: parent
        radius: height / 2
        look: root.look
        fill: root.look.lifted
        elevation: 2
    }
    RowLayout {
        id: row
        anchors.verticalCenter: parent.verticalCenter
        x: 10
        width: parent.width - 24
        spacing: 9

        ProgressRing {
            progress: root.arrived ? 1 : root.shown ? root.shown.fraction : 0
            track: KodosiTheme.alpha(root.look.ink, 0.22)
        }
        PlainLabel {
            Layout.fillWidth: true
            text: root.label
            color: root.look.ink
            font.pixelSize: KodosiTheme.fontFootnote
            elide: Text.ElideMiddle
        }
        RollingText {
            visible: !!root.shown && !root.arrived
            text: root.percent
            color: root.look.inkMuted
            font.pixelSize: KodosiTheme.fontFootnote
        }
    }
}
