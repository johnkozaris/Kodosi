import Kodosi 1.0
import QtQuick

/// A fact about the conversation, below the words that someone writes. It opens what belongs to it.
KKey {
    id: root

    required property Look look
    property Component menu: null
    property bool boxed: false
    property bool opens: menu !== null
    readonly property bool open: shown.opened
    readonly property bool lit: opens && (hovered || down || open)
    readonly property color ink: lit ? look.ink : look.inkMuted
    property alias marks: row.data

    function show(): bool {
        if (!visible || !opens)
            return false;
        shown.open();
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
            shown.close();
        else
            show();
    }

    KeyPopup {
        id: shown
        above: true
        gap: 6
        sourceComponent: root.menu
    }

    background: Bezel {
        visible: root.lit
        radius: root.boxed ? 8 : height / 2
        quiet: true
        look: root.look
        pressed: root.down
        fill: root.look.buttonFace(true)
    }
    contentItem: Item {
        Rectangle {
            anchors.fill: parent
            visible: root.boxed && !root.lit
            radius: 8
            color: KodosiTheme.alpha(root.look.ink, 0.06)
        }
        Row {
            id: row

            x: 10
            anchors.verticalCenter: parent.verticalCenter
            spacing: 6
        }
    }
}
