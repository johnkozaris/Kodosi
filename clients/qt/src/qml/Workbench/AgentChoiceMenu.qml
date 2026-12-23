pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

KMenu {
    id: root

    property var options: []
    property string current: ""
    property string note: ""

    signal picked(string id)

    minimumWidth: 200

    MenuItems {
        menu: root
        model: root.options

        KMenuItem {
            required property var modelData

            text: modelData.label
            hint: modelData.detail || ""
            current: modelData.id === root.current
            enabled: modelData.enabled !== false
            onTriggered: {
                if (modelData.id !== root.current)
                    root.picked(modelData.id)
            }
        }
    }
    Footnote {
        visible: root.note.length > 0
        width: root.availableWidth
        height: visible ? implicitHeight : 0
        leftPadding: 8
        rightPadding: 8
        topPadding: 6
        bottomPadding: 4
        text: root.note
        wraps: true
    }
}
