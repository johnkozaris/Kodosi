import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// A blocked person.
RowLayout {
    id: root

    required property var modelData
    readonly property string fullName: modelData.displayName || modelData.handle

    spacing: 10

    PersonAvatar { name: root.fullName; key: root.modelData.userId; size: 28 }
    PlainLabel { text: root.fullName }
    Footnote { Layout.fillWidth: true; text: "@" + root.modelData.handle }
    KButton {
        compact: true
        text: qsTr("Unblock")
        variant: KButton.Ghost

        onClicked: Models.People.unblock(root.modelData.handle)
    }
}
