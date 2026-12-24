import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

/// Asks before a link opens another app, and says why Kodosi opens none.
KDialog {
    id: root

    property url link
    property string target: ""
    property string reason: ""
    property bool onCanvas: false
    readonly property bool refused: reason.length > 0

    function ask(asked: url, shown: string, fromCanvas: bool): void {
        if (visible)
            return;
        link = asked;
        target = shown;
        reason = "";
        onCanvas = fromCanvas;
        open();
    }

    function refuse(shown: string, why: string): void {
        if (visible)
            return;
        target = shown;
        reason = why;
        open();
    }

    standardButtons: refused ? Dialog.Ok | Dialog.Apply : Dialog.Ok | Dialog.Cancel
    title: refused ? qsTr("Kodosi does not open this link") : qsTr("Open this link in another app?")
    action: refused ? "" : qsTr("Open")
    onAboutToShow: if (refused) standardButton(Dialog.Apply).text = qsTr("Copy Link")
    onAccepted: {
        if (!refused)
            Qt.openUrlExternally(link);
    }
    onApplied: {
        Models.DesktopFiles.copyText(target);
        close();
    }

    Column {
        width: 380
        spacing: 10

        PlainLabel {
            width: parent.width
            visible: root.refused
            text: root.reason
            color: KodosiTheme.inkMuted
            wraps: true
        }
        PlainLabel {
            width: parent.width
            text: root.target
            wrapMode: Text.WrapAnywhere
        }
        PlainLabel {
            width: parent.width
            visible: !root.refused
            text: root.onCanvas ? qsTr("The link comes from a canvas. Open it only if you trust it.")
                : qsTr("The link comes from terminal output. Open it only if you trust it.")
            color: KodosiTheme.inkMuted
            wraps: true
        }
    }
}
