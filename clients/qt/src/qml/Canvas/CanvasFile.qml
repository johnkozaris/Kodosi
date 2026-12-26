import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property string sessionId
    required property var item
    property bool local: false
    /// The canvas has a view for it, which needs a web page.
    readonly property bool shows: !FileKinds.isDocument(item.kind) || (item.view ?? "").length > 0

    EmptyState {
        anchors.centerIn: parent
        width: Math.min(340, parent.width - 32)
        title: root.item.name
        message: FileKinds.name(root.item.kind, root.item.view) + " · " + FileKinds.size(root.item.bytes || 0)
            + (root.shows && !Models.CanvasWeb.available ? "\n" + qsTr("This computer does not let Kodosi show pages in a sandbox.") : "")
        art: IconTile {
            iconName: FileKinds.glyph(root.item.kind)
            size: 56
        }

        KButton {
            Layout.fillWidth: true
            visible: root.local
            text: qsTr("Open in its app")
            iconName: "open"
            variant: KButton.Primary
            onClicked: Models.DesktopFiles.openPath(root.item.recoveredPath || root.item.key)
        }
        KButton {
            Layout.fillWidth: true
            text: qsTr("Save a copy")
            iconName: "save"
            onClicked: Models.CanvasFiles.saveCopy(root.sessionId, root.item.key)
        }
    }
}
