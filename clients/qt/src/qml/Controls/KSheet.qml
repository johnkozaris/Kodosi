import Kodosi 1.0
import QtQuick.Controls.Basic

/// A modal sheet in the middle of the window.
KPopover {
    property real widest: 460

    focus: true
    modal: true
    parent: Overlay.overlay
    radius: KodosiTheme.radiusSheet
    elevation: 3
    width: Math.min(widest, parent ? parent.width - 32 : widest)
    x: parent ? (parent.width - width) / 2 : 0
    y: parent ? (parent.height - height) / 2 : 0
}
