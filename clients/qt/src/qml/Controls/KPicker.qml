pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

KButton {
    id: picker

    property var values: []
    property string current: ""

    signal picked(string value)

    compact: true
    iconName: "chevrons"
    iconTrailing: true
    text: (values.find(entry => entry.value === current) || values[0] || { label: "" }).label
    onClicked: choices.popup(picker, 0, picker.height + 4)

    KMenu {
        id: choices

        MenuItems {
            menu: choices
            model: picker.values

            KMenuItem {
                required property var modelData
                text: modelData.label
                current: modelData.value === picker.current
                onTriggered: picker.picked(modelData.value)
            }
        }
    }
}
