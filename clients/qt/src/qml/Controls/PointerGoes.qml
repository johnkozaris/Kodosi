import QtQuick

/// Tells when the pointer goes to an item. One that comes under a pointer that rests is not meant.
HoverHandler {
    property bool seen: false
    property point last

    signal pointed

    onHoveredChanged: {
        if (!hovered)
            seen = false
    }
    onPointChanged: {
        if (!hovered)
            return
        const at = point.scenePosition
        const moved = seen && (at.x !== last.x || at.y !== last.y)
        last = at
        seen = true
        if (moved)
            pointed()
    }
}
