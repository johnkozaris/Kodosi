pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// The model of an agent, and how much it thinks and remembers.
Column {
    id: root

    required property AgentChoice choice

    signal picked(string kind, string value)
    signal closed()

    function reset(): void {
        list.reset()
    }

    width: 310

    PickerList {
        id: list
        rows: root.choice.modelRows
        listWidth: root.width
        onPicked: id => root.picked("model", id === "menu.default" ? "" : id)
        onClosed: root.closed()
    }
    MenuDivider { visible: effort.visible }
    EffortMeter {
        id: effort
        visible: options.length > 0
        width: parent.width
        options: root.choice.efforts.map(entry => ({ id: entry.id, label: Models.Agents.effort(entry.id) }))
        current: root.choice.plan?.effortId ?? ""
        onPicked: value => root.picked("effort", value)
    }
    MenuDivider { visible: context.visible }
    ContextMeter {
        id: context
        visible: options.length > 0
        width: parent.width
        options: root.choice.plan?.contexts ?? []
        current: root.choice.plan?.contextId ?? ""
        onPicked: value => root.picked("context", value)
    }
}
