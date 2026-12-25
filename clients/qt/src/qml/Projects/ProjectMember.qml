pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

/// Somebody in the project, with what can be done about them.
RowLayout {
    id: root

    required property var modelData
    /// The person here owns the project, so they can take others out.
    required property bool owner
    readonly property bool self: modelData.userId === Models.Account.userId
    readonly property string fullName: modelData.displayName || modelData.handle

    signal removalAsked()
    signal blockAsked()
    signal reportAsked()

    spacing: 10

    PersonAvatar { name: root.fullName; key: root.modelData.userId; size: 28; isSelf: root.self }
    ColumnLayout {
        Layout.fillWidth: true
        spacing: 0

        PlainLabel { Layout.fillWidth: true; text: root.self ? qsTr("%1 (you)").arg(root.fullName) : root.fullName; font.weight: Font.Medium }
        Caption { text: "@" + root.modelData.handle }
    }
    Tag { visible: root.modelData.isOwner === true; text: qsTr("Owner") }
    KIconButton {
        glyph: "more"
        size: 24
        visible: !root.self
        Accessible.name: qsTr("Options for %1").arg(root.fullName)
        open: menu.opened
        onClicked: menu.toggle()

        KeyPopup {
            id: menu

            sourceComponent: KMenu {
                KMenuItem {
                    visible: root.owner
                    text: qsTr("Remove from project")
                    iconName: "person-remove"
                    destructive: true
                    onTriggered: root.removalAsked()
                }
                KMenuItem {
                    text: qsTr("Block…")
                    iconName: "block"
                    destructive: true
                    onTriggered: root.blockAsked()
                }
                KMenuItem {
                    text: qsTr("Report…")
                    iconName: "flag"
                    destructive: true
                    onTriggered: root.reportAsked()
                }
            }
        }
    }
}
