import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// Changes what the agent of a session works with.
KMenu {
    id: root

    required property ChatModelChoice choice
    required property string sessionId

    function change(settings: var): void {
        Models.SessionActions.changeAgent(sessionId, settings)
    }

    cascade: true

    Caption {
        leftPadding: 10
        topPadding: 4
        bottomPadding: 2
        text: Models.Agents.label(root.choice.agent)
        font.weight: Font.Medium
    }
    AgentChoiceMenu {
        title: qsTr("Model")
        available: root.choice.changesModel && root.choice.live.model === true
        onAboutToShow: root.choice.launcher.askModels(root.choice.agent)
        hint: root.choice.modelHint
        options: root.choice.modelOptions
        current: root.choice.model
        note: root.choice.keepingNote
        onPicked: id => root.change({ model: id })
    }
    AgentChoiceMenu {
        title: qsTr("Effort")
        available: root.choice.live.effort === true && root.choice.effortOptions.length > 0
        hint: root.choice.effortHint
        options: root.choice.effortOptions
        current: root.choice.effort
        note: root.choice.keepingNote
        onPicked: id => root.change({ effort: id })
    }
    AgentChoiceMenu {
        title: qsTr("Context window")
        available: root.choice.live.context === true && root.choice.contextOptions.length > 1
        hint: root.choice.contextHint
        options: root.choice.contextOptions
        current: root.choice.context
        note: root.choice.keepingNote
        onPicked: id => root.change({ context: id })
    }
    KMenuItem {
        text: root.choice.fastTitle
        current: root.choice.fast
        visible: root.choice.live.fast === true
        onTriggered: root.change({ fast: !root.choice.fast })
    }
    AgentChoiceMenu {
        title: qsTr("Permissions")
        available: root.choice.changesModes
        hint: root.choice.permissionsHint
        options: root.choice.permissionOptions
        current: root.choice.permissions
        note: root.choice.turnNote
        onPicked: id => root.change({ permissions: id })
    }
    AgentChoiceMenu {
        title: qsTr("Verbosity")
        available: root.choice.output.length > 0
        hint: root.choice.outputHint
        options: root.choice.outputOptions
        current: root.choice.output
    }
}
