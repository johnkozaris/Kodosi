pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

Window {
    id: root

    readonly property bool offered: Models.Notes.offered
    /// The right side of a maximized window that is off the screen. Only Windows has one.
    property real hiddenWidth: 0

    function open(): void {
        if (!root.offered)
            return;
        page.active = true;
        Models.Windows.setState(root, Qt.WindowMinimized, false);
        root.visible = true;
        root.raise();
        root.requestActivate();
    }
    function toggle(): void {
        if (root.active)
            root.hide();
        else
            root.open();
    }

    color: KodosiTheme.surface
    flags: KodosiTheme.drawsTitleBar
        ? Qt.Window | Qt.ExpandedClientAreaHint | Qt.NoTitleBarBackgroundHint | Qt.CustomizeWindowHint
        : Qt.Window
    objectName: "window.notes"
    title: qsTr("Notes")
    transientParent: null
    visible: false

    onClosing: close => {
        close.accepted = false;
        root.hide();
    }
    onOfferedChanged: {
        if (root.offered)
            return;
        page.active = false;
        root.hide();
    }

    Loader {
        id: page

        anchors.fill: parent
        anchors.topMargin: KodosiTheme.drawsTitleBar ? KodosiTheme.titleBarHeight : 0
        anchors.rightMargin: root.hiddenWidth
        active: false
        focus: true
        sourceComponent: NotesPage {
            backgroundColor: root.color
            focus: ready
            up: root.visible
        }
    }
    Item {
        visible: KodosiTheme.drawsTitleBar
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.rightMargin: root.hiddenWidth
        height: KodosiTheme.titleBarHeight

        DragHandler {
            target: null
            onActiveChanged: if (active) root.startSystemMove()
        }
        TapHandler {
            onDoubleTapped: root.visibility === Window.Maximized ? root.showNormal() : root.showMaximized()
        }
        Row {
            anchors.right: parent.right
            anchors.rightMargin: KodosiTheme.frameInset
            anchors.verticalCenter: parent.verticalCenter
            spacing: 4

            KIconButton {
                glyph: "pin"
                active: Models.Windows.notesOnTop
                activeFocusOnTab: false
                focusPolicy: Qt.NoFocus
                Accessible.name: qsTr("Keep on top")
                onClicked: Models.Windows.notesOnTop = !Models.Windows.notesOnTop
            }
            WindowControls {}
        }
    }
    Timer {
        interval: 300000
        running: page.active && !root.visible
        onTriggered: page.active = false
    }
    Connections {
        function onNotebookChanged() {
            if (!page.active)
                return;
            page.active = false;
            page.active = root.offered && root.visible;
        }

        target: Models.Notes
    }
    Shortcut {
        sequences: Models.Shortcuts.keys.notes
        onActivated: root.toggle()
    }
    Shortcut {
        sequences: Models.Shortcuts.keys.close
        onActivated: root.hide()
    }
}
