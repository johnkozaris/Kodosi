import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

/// What opens below a key. The key closes it again.
KPopover {
    function toggle(): void {
        if (visible)
            close()
        else
            open()
    }

    y: parent ? parent.height + 6 : 0
    margins: 10
    radius: KodosiTheme.radiusLg
    fill: KodosiTheme.raised
    transformOrigin: Popup.TopLeft
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent
    focus: true
}
