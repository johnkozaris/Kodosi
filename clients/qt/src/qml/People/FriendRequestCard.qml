import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Somebody who wants to be a friend.
Item {
    id: root

    required property var modelData
    readonly property string fullName: modelData.displayName || modelData.handle

    implicitHeight: 64

    Raised { anchors.fill: parent; radius: KodosiTheme.radiusXl; fill: KodosiTheme.mix(KodosiTheme.raised, KodosiTheme.accentSoft, 0.6) }
    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: 14
        anchors.rightMargin: 12
        spacing: 12

        PersonAvatar { name: root.fullName; key: root.modelData.userId; size: 36 }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2

            PlainLabel { Layout.fillWidth: true; text: root.fullName; font.pixelSize: KodosiTheme.fontHeadline; font.weight: Font.DemiBold }
            Footnote { Layout.fillWidth: true; text: qsTr("Wants to be your friend") }
        }
        KButton {
            variant: KButton.Primary
            text: qsTr("Accept…")

            onClicked: Models.People.accept(root.modelData.handle)
        }
        KButton {
            text: qsTr("Decline")
            variant: KButton.Ghost

            onClicked: Models.People.decline(root.modelData.handle)
        }
        KButton {
            text: qsTr("Block…")
            variant: KButton.Ghost

            onClicked: Ask.block(root.modelData.handle, root.fullName)
        }
        KButton {
            text: qsTr("Report…")
            variant: KButton.Ghost

            onClicked: Ask.report(root.modelData.handle, root.fullName)
        }
    }
}
