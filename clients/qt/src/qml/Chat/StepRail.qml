import Kodosi 1.0
import QtQuick

/// The steps of an agent below each other, with a line that joins their marks.
Item {
    id: root

    default property alias steps: column.data
    property Look look: KodosiTheme.look

    function forceLayout(): void {
        column.forceLayout()
    }

    implicitHeight: column.implicitHeight + 4

    Rectangle {
        x: 10
        y: 14
        width: 1
        height: Math.max(0, column.implicitHeight - 28)
        color: root.look.hairline
    }
    Column {
        id: column

        x: 24
        width: parent.width - 24
        spacing: 2
    }
}
