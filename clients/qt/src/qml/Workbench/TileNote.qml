pragma ComponentBehavior: Bound
pragma Translator: "SessionTile"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// What the program of a session wants to say, under its terminal.
Item {
    id: root

    required property string sessionId
    required property var session
    required property Look look
    readonly property bool outside: root.session.programOutside === true
        && Models.DesktopState.notedOutside.indexOf(root.sessionId) < 0
    readonly property string noteText: root.session.programNote || ""
    readonly property bool hasProgramNote: !outside
        && noteText.length > 0
        && Models.DesktopState.dismissedNotes[root.sessionId] !== noteText
    readonly property bool shown: outside || hasProgramNote

    implicitHeight: Math.max(34, row.implicitHeight + 12)
    visible: shown
    opacity: shown ? 1 : 0

    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade; easing.type: Easing.OutCubic } }

    Rectangle {
        anchors.fill: parent
        radius: KodosiTheme.radiusSm
        color: root.look.raised
    }
    RowLayout {
        id: row

        anchors.fill: parent
        anchors.leftMargin: 12
        anchors.rightMargin: 6
        spacing: 8

        PlainLabel {
            Layout.fillWidth: true
            objectName: root.objectName + ".text"
            Accessible.id: objectName
            text: root.outside
                ? qsTr("%1 started by hand doesn't see Kodosi. Start it from Kodosi next time.")
                    .arg(Models.DesktopSettings.agentLabel(root.session.program || ""))
                : root.noteText
            color: root.look.inkMuted
            font.pixelSize: KodosiTheme.fontFootnote
            wrapMode: Text.WordWrap
            maximumLineCount: root.outside ? 2 : 3
            elide: Text.ElideRight
        }
        KIconButton {
            objectName: root.objectName + ".dismiss"
            Accessible.name: qsTr("Dismiss")
            glyph: "close"
            size: 22
            terminalLook: root.look
            onClicked: root.outside
                ? Models.DesktopState.noteOutside(root.sessionId)
                : Models.DesktopState.dismissNote(root.sessionId, root.noteText)
        }
    }
}
