pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// Several files that an agent changed in one step. It opens to show them.
Column {
    id: root

    required property var batch
    required property bool open
    required property Look look
    property string findTarget: ""

    signal toggled()
    signal held()

    spacing: 4

    KKey {
        id: head

        width: parent.width
        implicitHeight: KodosiTheme.scaled(28)
        focusInk: root.look.accentStrong
        text: qsTr("Changed %n files", "", root.batch.count || 0)
        onClicked: root.toggled()
        StepMark {
            look: root.look
            color: root.look.surface

            KIcon {
                anchors.centerIn: parent
                size: 10
                name: "edit"
                color: root.look.inkMuted
            }
        }
        fill: hovered ? root.look.raised : "transparent"
        contentItem: RowLayout {
            spacing: 8

            Footnote {
                Layout.fillWidth: true
                text: head.text
                color: root.look.ink
            }
            ChangeCount {
                added: root.batch.added ?? 0
                removed: root.batch.removed ?? 0
                look: root.look
            }
            FoldTriangle {
                open: root.open
                color: root.look.inkFaint
            }
        }
    }
    Loader {
        active: root.open
        visible: active
        width: parent.width
        sourceComponent: ChangedFiles {
            files: root.batch.files || []
            look: root.look
            targetKey: {
                const prefix = (root.batch.id || "") + ":"
                return root.findTarget.startsWith(prefix) ? root.findTarget.slice(prefix.length) : ""
            }
            onHeld: root.held()
        }
    }
}
