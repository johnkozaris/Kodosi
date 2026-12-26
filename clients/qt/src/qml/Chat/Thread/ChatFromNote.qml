pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// The note that a question is about: one quiet line below the words, which opens what is written there.
Column {
    id: root

    required property var note
    required property bool open
    required property Look look
    required property real widest
    readonly property string name: note.name || ""
    readonly property string words: note.text || ""

    signal toggleRequested

    spacing: 4

    KKey {
        id: line

        width: Math.min(implicitWidth, root.widest)
        implicitWidth: face.implicitWidth
        implicitHeight: KodosiTheme.scaled(24)
        padding: 0
        enabled: root.words.length > 0
        focusInk: root.look.accentStrong
        Accessible.role: enabled ? Accessible.Button : Accessible.StaticText
        Accessible.name: qsTr("From the note %1").arg(root.name)
        Accessible.checkable: enabled
        Accessible.checked: root.open
        onClicked: root.toggleRequested()
        contentItem: RowLayout {
            id: face

            spacing: 5

            KIcon {
                size: KodosiTheme.scaled(11)
                name: "notes"
                color: root.look.inkMuted
            }
            Footnote {
                Layout.fillWidth: true
                text: Prose.escaped(qsTr("From the note %1")).arg("<b>" + Prose.escaped(root.name) + "</b>")
                textFormat: Text.StyledText
                color: line.hovered && line.enabled ? root.look.ink : root.look.inkMuted
                Accessible.ignored: true
            }
            FoldTriangle {
                visible: line.enabled
                open: root.open
                color: root.look.inkMuted
            }
        }
    }
    Loader {
        active: root.open && root.words.length > 0
        visible: active
        sourceComponent: Item {
            implicitWidth: written.x + written.width
            implicitHeight: written.implicitHeight

            Rectangle {
                x: 4
                width: 1
                height: parent.height
                color: root.look.hairline
            }
            KReadOnlyText {
                id: written

                x: 14
                width: Math.min(implicitWidth, root.widest - x)
                text: root.words
                look: root.look
                color: root.look.inkMuted
                font.pixelSize: KodosiTheme.fontFootnote
            }
        }
    }
}
