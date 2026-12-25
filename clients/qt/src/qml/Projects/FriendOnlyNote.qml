import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Says that a member of the project shows sessions here only to friends, and offers to become one.
Rectangle {
    id: root

    required property var modelData
    readonly property bool asked: Models.People.outgoing.some(request => request.userId === modelData.userId)

    implicitHeight: row.implicitHeight + 12
    radius: KodosiTheme.radiusMd
    color: KodosiTheme.raised

    RowLayout {
        id: row

        anchors.fill: parent
        anchors.leftMargin: 12
        anchors.rightMargin: root.asked ? 12 : 6
        spacing: 10

        KIcon { size: KodosiTheme.scaled(14); name: "friends"; color: KodosiTheme.inkMuted }
        PlainLabel {
            text: qsTr("%1 shares sessions here with friends only.").arg(root.modelData.displayName || root.modelData.handle)
            font.pixelSize: KodosiTheme.fontFootnote
            wraps: true
        }
        Footnote {
            visible: root.asked
            text: qsTr("Request sent")
        }
        KButton {
            visible: !root.asked
            compact: true
            variant: KButton.Tinted
            text: qsTr("Add friend")
            onClicked: Models.People.befriend(root.modelData.handle)
        }
    }
}
