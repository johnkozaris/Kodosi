import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// What someone can do with a file on the canvas.
KMenu {
    id: root

    required property string sessionId
    required property bool local
    /// How the question about the file is called. Empty where nobody can be asked.
    required property string askTitle
    required property int files
    /// Someone can draw on a picture of it.
    required property bool takesMarks
    property var file: null
    readonly property bool there: !!file && file.missing !== true

    signal asked(string key)
    signal marked()

    function openFor(shown: var, source: Item, position: point): void {
        file = shown;
        popupFor(source, position);
    }

    KMenuItem {
        text: qsTr("Save a copy")
        iconName: "save"
        visible: root.there
        onTriggered: Models.CanvasFiles.saveCopy(root.sessionId, root.file.key)
    }
    KMenuItem {
        text: qsTr("Show in folder")
        iconName: "folder"
        visible: root.local && root.there
        onTriggered: Models.DesktopFiles.showInFolder(root.file.recoveredPath || root.file.key)
    }
    KMenuItem {
        text: root.askTitle
        iconName: "message-agent"
        visible: root.askTitle.length > 0
        onTriggered: root.asked(root.file.key)
    }
    KMenuItem {
        text: qsTr("Markup")
        iconName: "edit"
        visible: root.takesMarks
        onTriggered: root.marked()
    }
    KMenuItem {
        text: qsTr("Remove from canvas")
        iconName: "close"
        onTriggered: Models.Canvas.remove(root.sessionId, root.file.key)
    }
    KMenuItem {
        text: qsTr("Remove all from canvas")
        iconName: "close"
        visible: root.files > 1
        onTriggered: Models.Canvas.removeAll(root.sessionId)
    }
    KMenuSeparator { visible: trashItem.visible }
    KMenuItem {
        id: trashItem

        text: qsTr("Move to trash")
        iconName: "trash"
        destructive: true
        visible: root.there
        onTriggered: Models.Canvas.trash(root.sessionId, root.file.key)
    }
}
