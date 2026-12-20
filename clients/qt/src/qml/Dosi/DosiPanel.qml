pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

FocusScope {
    id: root

    signal settingsRequested

    objectName: "dosi.panel"
    Accessible.role: Accessible.Pane
    Accessible.name: "Dosi"
    onActiveFocusChanged: Models.DesktopState.dosiTakesKeys = activeFocus
    onVisibleChanged: {
        if (!visible)
            return
        arrive.play()
        Qt.callLater(composer.focusField)
    }

    Connections {
        function onDosiFindRequested() {
            thread.find()
        }

        target: Models.DesktopState
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        DosiThread {
            id: thread
            Layout.fillWidth: true
            Layout.fillHeight: true
            listening: composer.focused
            opacity: arrive.progress
            transform: Arrive { id: arrive; delay: 120; rise: 8 }
            onSettingsRequested: root.settingsRequested()
            onComposerRequested: {
                composer.focusField()
                composer.toEnd()
            }
        }
        Loader {
            Layout.fillWidth: true
            active: Models.Dosi.canvas.hasDesktopRun === true
            visible: active
            sourceComponent: WindowControl {
                session: Models.Dosi.canvas
                sessionId: session.id || ""
            }
        }
        DosiComposer {
            id: composer
            Layout.fillWidth: true
        }
    }
}
