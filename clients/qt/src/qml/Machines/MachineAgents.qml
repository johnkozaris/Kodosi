pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The agents of a computer: what is installed, what has an update, and what did not work.
ColumnLayout {
    id: root

    required property var launcher
    required property bool online
    readonly property var agents: {
        const all = online ? launcher.agents : []
        const here = agent => agent.installed || setsUp(agent)
        return all.filter(here).concat(all.filter(agent => !here(agent)))
    }
    readonly property var updatable: agents
        .filter(agent => !setsUp(agent) && agent.update?.updateAvailable === true && agent.update.canUpdate)

    /// The person runs the command of a failed task by hand.
    signal sessionAsked(command: string)

    /// An agent is installed or updated as long as its task has no failure.
    function setsUp(agent: var): bool {
        return !!agent.task && !agent.task.failure
    }

    Layout.fillWidth: true
    spacing: 8
    visible: agents.length > 0

    RowLayout {
        Layout.fillWidth: true
        Layout.minimumHeight: 28
        spacing: 8

        Caption {
            Layout.fillWidth: true
            Layout.leftMargin: 4
            text: qsTr("Agents")
            font.weight: Font.Medium
        }
        BreathingDot {
            visible: root.launcher.checkingUpdates
            color: KodosiTheme.glowOrange
        }
        Footnote {
            visible: root.launcher.checkingUpdates
            text: qsTr("Checking…")
        }
        KButton {
            compact: true
            variant: KButton.Ghost
            text: qsTr("Check for updates")
            visible: !root.launcher.checkingUpdates

            onClicked: root.launcher.checkUpdates()
        }
        KButton {
            compact: true
            variant: KButton.Primary
            text: qsTr("Update all")
            visible: root.updatable.length > 1

            onClicked: root.updatable.forEach(agent => root.launcher.setUp(agent.agent, "update"))
        }
    }
    ListGroup {
        Layout.fillWidth: true

        Repeater {
            model: root.agents

            delegate: ListRow {
                id: agentRow

                required property var modelData
                readonly property string agentId: modelData.agent
                readonly property bool installed: modelData.installed
                readonly property bool running: root.setsUp(modelData)
                readonly property bool updating: running && modelData.task.kind === "update"
                readonly property var versions: modelData.update ?? null
                readonly property bool upToDate: installed && versions !== null && !versions.updateAvailable
                    && !!versions.installedVersion && !!versions.latestVersion

                minimumHeight: 56
                title: Models.Agents.label(agentId)
                titleColor: (installed || running) ? KodosiTheme.ink : KodosiTheme.inkMuted
                monoSubtitle: installed && subtitle.length > 0
                subtitle: !installed ? (running ? "" : qsTr("Not installed"))
                    : versions?.updateAvailable ? versions.installedVersion + " → " + versions.latestVersion
                                                : versions?.installedVersion ?? ""

                leading: AgentMark {
                    program: agentRow.agentId
                    size: 28
                    asleep: !agentRow.installed && !agentRow.running
                    working: agentRow.running
                }
                BreathingDot {
                    visible: agentRow.updating
                    color: KodosiTheme.glowOrange
                }
                Footnote {
                    visible: agentRow.updating
                    text: qsTr("Updating…")
                }
                StatusSign {
                    visible: !agentRow.running && agentRow.upToDate
                    session: ({ sign: "done", signLabel: qsTr("Up to date") })
                }
                KButton {
                    compact: true
                    variant: KButton.Secondary
                    text: qsTr("Update")
                    visible: !agentRow.running && agentRow.installed && !agentRow.upToDate && agentRow.versions?.canUpdate === true

                    onClicked: root.launcher.setUp(agentRow.agentId, "update")
                }
                AgentInstallKey {
                    visible: !agentRow.installed && !agentRow.updating
                    launcher: root.launcher
                    agent: agentRow.modelData
                }
            }
        }
    }
    Repeater {
        model: root.agents.filter(agent => !!agent.task?.failure)

        delegate: RowLayout {
            id: failedRow

            required property var modelData
            readonly property var failure: modelData.task.failure

            Layout.fillWidth: true
            spacing: 10

            PlainLabel {
                text: failedRow.failure.message
                wraps: true
                padding: 10
                leftPadding: 12
                font.pixelSize: KodosiTheme.fontFootnote
                background: Raised {
                    radius: KodosiTheme.radiusMd
                }
            }
            KButton {
                readonly property string command: failedRow.failure.command ?? ""

                compact: true
                variant: KButton.Secondary
                text: command.length > 0 ? qsTr("Run in a session") : qsTr("Try again")

                onClicked: {
                    if (command.length > 0)
                        root.sessionAsked(command);
                    else
                        root.launcher.setUp(failedRow.modelData.agent, failedRow.modelData.task.kind);
                }
            }
        }
    }
}
