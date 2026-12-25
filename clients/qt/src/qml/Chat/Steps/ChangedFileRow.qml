pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// One of several changed files. It opens to show its lines.
Column {
    id: root

    signal toggled

    required property var file
    required property bool open
    required property Look look

    spacing: 4

    KKey {
        id: key

        width: parent.width
        implicitHeight: KodosiTheme.scaled(26)
        focusInk: root.look.accentStrong
        text: root.file.path || ""
        onClicked: root.toggled()
        fill: root.open || key.hovered ? root.look.raised : "transparent"
        contentItem: RowLayout {
            spacing: 6

            Caption {
                Layout.fillWidth: true
                text: key.text
                color: root.look.ink
                font.family: "monospace"
                elide: Text.ElideLeft
            }
            ChangeCount {
                added: root.file.added ?? 0
                removed: root.file.removed ?? 0
                look: root.look
            }
        }
    }
    Loader {
        active: root.open && (root.file.lines || []).length > 0
        visible: active
        width: parent.width
        sourceComponent: ChangeLines {
            lines: root.file.lines
            more: root.file.more === true
            look: root.look
        }
    }
}
