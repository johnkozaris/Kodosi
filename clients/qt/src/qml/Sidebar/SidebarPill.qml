import Kodosi 1.0
import QtQuick

/// The raised ground of the selected row in the sidebar. It glides from one row to the next.
SelectionPill {
    id: root

    /// The column with the rows.
    required property Item column
    property Item target: null

    function claim(row: Item, selected: bool): void {
        if (selected)
            target = row
        else if (target === row)
            target = null
    }

    x: column.x
    y: column.y + Place.within(root.target, root.column).y
    width: column.width
    height: root.target?.height ?? 0
    radius: KodosiTheme.radiusMd
    fill: KodosiTheme.raised

    Behavior on y { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
    Behavior on height { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
}
