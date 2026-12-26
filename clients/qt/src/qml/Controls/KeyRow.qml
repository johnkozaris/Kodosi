import QtQuick
import QtQuick.Layouts

/// Keys beside each other, or one below the other where their words need more room.
GridLayout {
    id: root

    required property real room

    columns: {
        let whole = -columnSpacing;
        for (const key of children)
            whole += key.visible ? key.implicitWidth + columnSpacing : 0;
        return whole > room ? 1 : Math.max(1, children.length);
    }
    columnSpacing: 8
    rowSpacing: 8
}
