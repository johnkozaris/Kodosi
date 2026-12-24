pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

Item {
    id: root

    property string title: ""
    property string addName: ""
    property bool interactive: true
    property bool foldable: false
    property bool folded: false
    property var projects: []
    property bool unread: false
    property var waitingSession: null

    signal clicked
    signal addClicked

    width: parent ? parent.width : 0
    height: 28

    KKey {
        id: titleButton
        underlined: true
        anchors.left: parent.left
        anchors.right: add.visible ? add.left : parent.right
        anchors.rightMargin: 4
        height: parent.height
        enabled: root.interactive
        activeFocusOnTab: root.interactive
        hoverEnabled: root.interactive
        Accessible.name: root.title
        Accessible.description: root.foldable ? (root.folded ? qsTr("Collapsed") : qsTr("Expanded")) : ""
        contentItem: RowLayout {
            spacing: 6
            Footnote {
                Layout.leftMargin: 8
                text: root.title
                color: titleButton.enabled && titleButton.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                font.weight: Font.DemiBold
                verticalAlignment: Text.AlignVCenter
            }
            FoldTriangle {
                visible: root.foldable
                size: KodosiTheme.scaled(8)
                open: !root.folded
            }
            Item { Layout.fillWidth: true }
            Loader {
                active: root.folded
                visible: active
                sourceComponent: FoldMarks {
                    projects: root.projects
                    unread: root.unread
                    waitingSession: root.waitingSession
                }
            }
        }
        onClicked: root.clicked()
    }
    KIconButton {
        id: add
        anchors.right: parent.right
        anchors.rightMargin: 2
        anchors.verticalCenter: parent.verticalCenter
        size: 22
        glyph: "add"
        visible: root.addName.length > 0
        Accessible.name: root.addName
        onClicked: root.addClicked()
    }
}
