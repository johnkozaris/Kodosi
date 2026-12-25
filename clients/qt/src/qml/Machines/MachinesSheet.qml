pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The computers of a person: what each does now, how it sleeps, and the agents on it.
KSheet {
    id: root

    property string shown: ""
    readonly property var machines: Models.Devices.machines
    readonly property bool listed: machines.length > 1
    readonly property int index: Math.max(0, machines.findIndex(entry => entry.deviceId === shown))
    readonly property var machine: machines[index] || ({})
    readonly property bool own: machine.here === true
    readonly property bool canSleep: machine.canSleep === true
    readonly property var launcher: own ? Models.Launcher : Models.Launcher.of(machine.deviceId || "")

    function openAt(computer: string): void {
        shown = computer;
        open();
    }

    padding: 0
    widest: listed ? 760 : 520

    Models.AgentsLook {
        launcher: root.launcher
        updates: true
        active: root.opened && root.machine.online === true
    }

    contentItem: ColumnLayout {
        spacing: 0

        SheetHead {
            title: qsTr("Machines")
            onCloseRequested: root.close()
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.bottomMargin: 22
            Layout.minimumHeight: root.listed ? 210 : 0
            spacing: 0

            MachineList {
                Layout.alignment: Qt.AlignTop
                Layout.leftMargin: 14
                Layout.preferredWidth: 228
                visible: root.listed
                machines: root.machines
                index: root.index
                onChosen: deviceId => root.shown = deviceId
            }
            Flickable {
                Layout.alignment: Qt.AlignTop
                Layout.fillWidth: true
                Layout.preferredHeight: root.parent ? Math.max(360, Math.min(580, root.parent.height - 140)) : 520
                contentWidth: width
                contentHeight: detail.implicitHeight
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: KScrollBar { policy: KScrollBar.AsNeeded }

                ColumnLayout {
                    id: detail

                    width: parent.width
                    spacing: 18

                    MachineHead {
                        Layout.fillWidth: true
                        Layout.leftMargin: 22
                        Layout.rightMargin: 22
                        machine: root.machine
                        onSleepAsked: sleep.ask()
                    }
                    ProblemNote {
                        Layout.fillWidth: true
                        Layout.leftMargin: 22
                        Layout.rightMargin: 22
                        text: root.machine.problem || ""
                    }
                    MachinePower {
                        Layout.fillWidth: true
                        Layout.leftMargin: 22
                        Layout.rightMargin: 22
                        machine: root.machine
                        onTestAsked: testWake.ask()
                    }
                    MachineAgents {
                        Layout.leftMargin: 22
                        Layout.rightMargin: 22
                        launcher: root.launcher
                        online: root.machine.online === true
                        onSessionAsked: command => {
                            if (Models.SessionActions.create("", "", command, root.own ? "" : root.machine.deviceId))
                                root.close();
                        }
                    }
                }
            }
        }
    }
    component MachineQuestion: Question {
        property string deviceId: ""
        property string label: ""

        property string warning: ""
        property bool checking: false
        readonly property bool valid: root.opened && root.canSleep && root.machine.deviceId === deviceId
            && (root.machine.sleepWarning || "") === warning && (!checking || root.machine.canTest === true)

        function ask(): void {
            deviceId = root.machine.deviceId;
            label = root.machine.label || "";
            warning = root.machine.sleepWarning || "";
            if (valid)
                open();
        }

        onValidChanged: {
            if (!valid && visible)
                reject();
        }
    }
    MachineQuestion {
        id: sleep

        title: qsTr("Put %1 to sleep?").arg(label)
        message: [qsTr("Its sessions pause until it wakes."), sleep.warning].filter(part => part.length > 0).join("\n\n")
        action: qsTr("Sleep")

        onAccepted: if (valid) Models.Devices.sleep(deviceId)
    }
    MachineQuestion {
        id: testWake
        checking: true

        title: qsTr("Check that %1 wakes from sleep?").arg(label)
        message: qsTr("Kodosi puts it to sleep, then wakes it.")
        action: qsTr("Check")

        onAccepted: if (valid) Models.Devices.testWake(deviceId)
    }
}
