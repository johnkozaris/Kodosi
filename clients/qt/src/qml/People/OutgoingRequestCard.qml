import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// A person who was asked to be a friend and has not answered yet.
Rectangle {
    id: root

    required property var modelData

    implicitWidth: row.implicitWidth + 18
    implicitHeight: 32
    radius: 16
    color: KodosiTheme.alpha(KodosiTheme.ink, 0.06)

    RowLayout {
        id: row

        x: 10
        anchors.verticalCenter: parent.verticalCenter
        spacing: 6

        Footnote {
            text: qsTr("Request sent to %1").arg(root.modelData.displayName || root.modelData.handle)
        }
        KIconButton {
            Accessible.name: qsTr("Cancel request")
            glyph: "close"
            size: 22

            onClicked: Models.People.cancel(root.modelData.handle)
        }
    }
}
