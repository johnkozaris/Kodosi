pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

Column {
    id: root

    required property string identifier
    required property var rows
    required property var plan

    signal picked(string kind, string value)
    signal closed()

    function reset(): void {
        list.reset()
    }

    width: 310

    component Divider: Rectangle {
        width: parent.width
        height: 1
        color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
    }

    PickerList {
        id: list
        rows: root.rows
        listWidth: root.width
        objectName: root.identifier + ".list.model"
        Accessible.id: objectName
        onPicked: id => root.picked("model", id === "menu.default" ? "" : id)
        onClosed: root.closed()
    }
    Divider { visible: effort.visible }
    EffortMeter {
        id: effort
        visible: options.length > 0
        width: parent.width
        options: (root.plan?.efforts || []).map(entry => ({ id: entry.id, label: Models.DesktopSettings.effortLabel(entry.id) }))
        current: root.plan?.effortId || ""
        objectName: root.identifier + ".effort"
        Accessible.id: objectName
        onPicked: value => root.picked("effort", value)
    }
    Divider { visible: context.visible }
    ContextMeter {
        id: context
        visible: options.length > 0
        width: parent.width
        options: root.plan?.contexts || []
        current: root.plan?.contextId || ""
        objectName: root.identifier + ".context"
        Accessible.id: objectName
        onPicked: value => root.picked("context", value)
    }
}
