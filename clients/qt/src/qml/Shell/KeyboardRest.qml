import QtQuick

/// Qt leaves the keyboard in an item that hides, so what someone types next goes where they cannot see it.
/// This item takes the keyboard instead. The other one gets it back when it shows again and nothing else took it.
Item {
    id: root

    readonly property Item holder: Window.activeFocusItem
    readonly property bool unseen: !!holder && !holder.visible
    property Item hidden: null

    /// Nobody took the keyboard.
    signal rested

    function rest(): void {
        if (!unseen)
            return;
        hidden = holder;
        forceActiveFocus();
        // A parent that takes the keyboard would hand it straight back.
        hidden.focus = false;
        // What shows itself in the same moment asks for the keyboard later in this turn, and goes first.
        Qt.callLater(offer);
    }
    function offer(): void {
        if (activeFocus)
            rested();
    }

    // A menu hides before it gives the keyboard back itself.
    onUnseenChanged: if (unseen) Qt.callLater(rest)
    onActiveFocusChanged: if (!activeFocus) hidden = null

    Connections {
        function onVisibleChanged(): void {
            if (root.hidden.visible)
                root.hidden.forceActiveFocus();
        }

        target: root.hidden
    }
}
