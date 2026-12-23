import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

/// Asks once more before something happens.
KDialog {
    id: root

    property string message: ""

    standardButtons: Dialog.Ok | Dialog.Cancel
    width: 340 + leftPadding + rightPadding

    PlainLabel {
        width: 340
        text: root.message
        color: KodosiTheme.inkMuted
        wraps: true
    }
}
