import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// Shares the stage out between the sessions on its two sides.
Item {
    id: root

    required property var divider
    /// It stands between two rows, and not between two columns of a row.
    readonly property bool rows: divider.column === 0
    // The screen reader reads these.
    readonly property real value: divider.percentage
    readonly property real minimumValue: 0
    readonly property real maximumValue: 100
    readonly property real stepSize: 1

    /// Gives how far it went.
    function move(pixels: real): real {
        return Models.SessionTiling.moveDivider(divider.row, divider.column, pixels);
    }

    Accessible.role: Accessible.Slider
    Accessible.name: rows ? qsTr("Resize session rows") : qsTr("Resize session columns")
    Accessible.description: qsTr("%1 percent").arg(Math.round(value))
    Accessible.focusable: true
    Accessible.onIncreaseAction: move(24)
    Accessible.onDecreaseAction: move(-24)
    activeFocusOnTab: visible

    Keys.onPressed: event => {
        const steps = rows ? { [Qt.Key_Up]: -24, [Qt.Key_Down]: 24 } : { [Qt.Key_Left]: -24, [Qt.Key_Right]: 24 };
        if (event.key in steps) {
            move(steps[event.key]);
            event.accepted = true;
        }
    }

    Rectangle {
        anchors.centerIn: parent
        width: root.rows ? Math.min(44, parent.width) : 3
        height: root.rows ? 3 : Math.min(44, parent.height)
        radius: 1.5
        color: root.activeFocus || drag.pressed ? KodosiTheme.accent : KodosiTheme.inkFaint
        opacity: root.activeFocus || drag.pressed ? 0.9 : drag.containsMouse ? 0.6 : 0

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionHover } }
    }
    MouseArea {
        id: drag

        property real from: 0

        /// Where the pointer is along the way of the divider, in the window, because the divider moves with it.
        function along(mouse: MouseEvent): real {
            const spot = mapToItem(null, mouse.x, mouse.y);
            return root.rows ? spot.y : spot.x;
        }

        anchors.fill: parent
        hoverEnabled: true
        preventStealing: true
        cursorShape: root.rows ? Qt.SizeVerCursor : Qt.SizeHorCursor
        onPressed: mouse => {
            root.forceActiveFocus();
            from = along(mouse);
        }
        onPositionChanged: mouse => {
            if (pressed)
                from += root.move(along(mouse) - from);
        }
    }
}
