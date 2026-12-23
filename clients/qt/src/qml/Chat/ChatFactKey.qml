import Kodosi 1.0
import QtQuick
import QtQuick.Templates as T

/// A fact about the conversation, below the words that someone writes. It opens what belongs to it.
KKey {
    id: root

    required property Look look
    property T.Popup menu: null
    property bool opens: menu !== null
    readonly property bool open: menu?.visible ?? false
    readonly property bool lit: opens && (hovered || down || open)
    readonly property color ink: lit ? look.ink : look.inkMuted
    property alias marks: row.data

    function show(): bool {
        if (!visible || !opens)
            return false;
        menu.open();
        return true;
    }

    implicitWidth: row.implicitWidth + 20
    implicitHeight: 30
    focusPolicy: opens ? Qt.StrongFocus : Qt.NoFocus
    underlined: true
    focusInk: look.accent
    Accessible.role: opens ? Accessible.ButtonMenu : Accessible.StaticText
    onClicked: {
        if (open)
            menu.close();
        else
            show();
    }

    background: Bezel {
        visible: root.lit
        radius: height / 2
        quiet: true
        look: root.look
        pressed: root.down
        fill: root.look.buttonFace(true)
    }
    contentItem: Item {
        Row {
            id: row

            x: 10
            anchors.verticalCenter: parent.verticalCenter
            spacing: 6
        }
    }
}
