import Kodosi 1.0
import QtQuick

/// Where a dragged folder of the same computer lands: a line above or below this one.
DropArea {
    id: root

    required property string folderId
    required property string computerId
    required property bool reorderable
    property bool below: false

    signal landed(dragged: string, below: bool)

    function dragged(drag: var): string {
        const folder = drag.getDataAsString("application/x-kodosi-sidebar-folder")
        const computer = drag.getDataAsString("application/x-kodosi-sidebar-folder-computer")
        return root.reorderable && folder !== root.folderId && computer === root.computerId ? folder : ""
    }

    keys: ["application/x-kodosi-sidebar-folder"]
    onEntered: drag => {
        drag.accepted = root.dragged(drag).length > 0
        if (drag.accepted)
            root.below = drag.y >= height / 2
    }
    onPositionChanged: drag => {
        if (containsDrag)
            root.below = drag.y >= height / 2
    }
    onDropped: drop => {
        const folder = root.dragged(drop)
        if (folder.length === 0)
            return
        drop.accept(Qt.MoveAction)
        root.landed(folder, drop.y >= height / 2)
    }

    Rectangle {
        visible: root.containsDrag
        x: 6
        y: root.below ? parent.height - height : 0
        width: parent.width - 12
        height: 2
        radius: 1
        color: KodosiTheme.accent
    }
}
