import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property string sessionId
    required property var item
    property bool local: false

    EmptyState {
        anchors.centerIn: parent
        width: Math.min(340, parent.width - 32)
        title: root.item.name
        message: FileKinds.name(root.item.kind, root.item.view) + " · " + FileKinds.size(root.item.bytes || 0)
            + (FileKinds.isDocument(root.item.kind) ? "" : "\n" + qsTr("This computer does not let Kodosi show pages in a sandbox."))
        art: IconTile {
            iconName: FileKinds.glyph(root.item.kind)
            size: 56
        }

        KButton {
            visible: root.local
            text: qsTr("Open in its app")
            iconName: "open"
            variant: KButton.Primary
            objectName: "canvas.file.open"
            Accessible.id: objectName
            onClicked: Models.DesktopFiles.openPath(root.item.recoveredPath || root.item.key)
        }
        KButton {
            text: qsTr("Save a copy")
            iconName: "save"
            objectName: "canvas.file.save"
            Accessible.id: objectName
            onClicked: Models.Canvas.saveCopy(root.sessionId, root.item.key)
        }
    }
}
