import QtQuick
import QtQuick.Templates as T

/// The menu or the popover of the key that holds it. It opens at the key, and the key closes it again.
Later {
    id: root

    /// It opens over the key.
    property bool above: false
    /// It ends where the key ends.
    property bool trailing: false
    property real gap: 4
    readonly property T.Popup popup: item as T.Popup
    readonly property bool opened: popup?.visible ?? false

    function open(): void {
        (made() as T.Popup).open();
    }
    function close(): void {
        popup?.close();
    }
    function toggle(): void {
        if (opened)
            close();
        else
            open();
    }

    onLoaded: {
        popup.parent = parent;
        popup.x = Qt.binding(() => root.trailing ? root.parent.width - root.popup.width : 0);
        popup.y = Qt.binding(() => root.above ? -root.popup.height - root.gap : root.parent.height + root.gap);
        popup.closePolicy = T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutsideParent;
        popup.transformOrigin = above ? (trailing ? T.Popup.BottomRight : T.Popup.BottomLeft) : trailing ? T.Popup.TopRight : T.Popup.TopLeft;
    }
}
