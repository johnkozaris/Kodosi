pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

FocusScope {
    Accessible.role: Accessible.Pane
    Accessible.name: "Dosi"
    onActiveFocusChanged: Models.Workbench.dosiTakesKeys = activeFocus
    onVisibleChanged: {
        if (!visible)
            return
        arrive.play()
        // At once: the keys that wait already are for this box, not for the terminal behind it.
        composer.focusField()
    }

    Connections {
        function onFindInDosi() {
            thread.find()
        }

        target: Ask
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
            onComposerRequested: composer.focusField()
        }
        Loader {
            Layout.fillWidth: true
            active: Models.Dosi.canvas.usesWindow === true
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
