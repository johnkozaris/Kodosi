pragma Translator: "AgentLauncher"

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// Where the agent opens, what it may do without asking, and how much it says.
PickerKey {
    id: root

    required property AgentChoice choice
    readonly property var info: choice.info

    visible: choice.installed && (choice.permissionChoices.length > 1 || choice.outputs.length > 0 || choice.offersChat)
    title: qsTr("More")
    quiet: choice.permissions === info?.defaultPermissions && choice.output === info?.defaultOutput && choice.chat === choice.offersChat
    Accessible.name: qsTr("More")
    Accessible.description: [AgentOptions.permissionLabel(choice.permissions)]
        .concat(choice.outputs.length > 0 ? [AgentOptions.outputLabel(choice.output)] : [])
        .concat(choice.offersChat ? [choice.chat ? qsTr("Chat") : qsTr("Terminal")] : []).join(", ")
    glyph: KIcon {
        size: KodosiTheme.scaled(11)
        name: "more"
        color: root.choice.permissions === "unrestricted" ? root.look.caution : Identity.kindTint(root.choice.agent)
    }
    menu: LauncherDropdown {
        parent: root

        contentItem: Column {
            width: 300

            ModeRow {
                visible: root.choice.offersChat
                width: parent.width
                title: qsTr("Opens in")
                options: [false, true].map(chat => ({ id: chat ? "chat" : "terminal", label: chat ? qsTr("Chat") : qsTr("Terminal"),
                    detail: Models.Agents.opening(root.info?.ownChat === true, chat), caution: false }))
                current: root.choice.chat ? "chat" : "terminal"
                onPicked: id => root.choice.pick("chat", id === "chat")
            }
            MenuDivider { visible: root.choice.offersChat }
            ModeRow {
                width: parent.width
                title: qsTr("Permissions")
                options: root.choice.permissionChoices.map(id => ({ id: id, label: AgentOptions.permissionLabel(id),
                    detail: AgentOptions.permissionDetail(root.choice.agent, id), caution: id === "unrestricted" }))
                current: root.choice.permissions
                onPicked: id => root.choice.pick("permissions", id)
            }
            MenuDivider { visible: root.choice.outputs.length > 0 }
            ModeRow {
                visible: root.choice.outputs.length > 0
                width: parent.width
                title: qsTr("Verbosity")
                options: root.choice.outputs.map(id => ({ id: id, label: AgentOptions.outputLabel(id), detail: AgentOptions.outputDetail(id),
                    caution: false }))
                current: root.choice.output
                onPicked: id => root.choice.pick("output", id)
            }
        }
    }
}
