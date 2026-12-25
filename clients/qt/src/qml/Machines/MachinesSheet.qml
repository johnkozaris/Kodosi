pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

KSheet {
    id: root

    property string shown: ""
    readonly property var machines: Models.Devices.machines
    readonly property bool listed: machines.length > 1
    readonly property int index: Math.max(0, machines.findIndex(entry => entry.deviceId === shown))
    readonly property var machine: machines[index] || ({})
    readonly property bool own: machine.here === true
    readonly property bool canSleep: machine.canSleep === true
    readonly property string keepAwake: machine.keepAwake || ""
    readonly property string wake: machine.wakes || ""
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

            Well {
                id: list

                Layout.alignment: Qt.AlignTop
                Layout.leftMargin: 14
                Layout.preferredWidth: 228
                implicitHeight: rows.implicitHeight + 12
                visible: root.listed
                radius: KodosiTheme.radiusXl
                Accessible.role: Accessible.List
                Accessible.name: qsTr("Machines")

                SelectionPill {
                    readonly property Item row: items.count > root.index ? items.itemAt(root.index) : null

                    x: 6
                    y: row ? rows.y + row.y : 6
                    width: rows.width
                    height: 44
                    radius: KodosiTheme.radiusLg
                    visible: row !== null

                    Behavior on y { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                }
                Column {
                    id: rows

                    x: 6
                    y: 6
                    width: list.width - 12
                    spacing: 2

                    Repeater {
                        id: items

                        model: root.machines

                        delegate: KKey {
                            id: row

                            required property var modelData
                            required property int index
                            readonly property bool selected: index === root.index

                            function go(step: int): void {
                                const next = root.machines[row.index + step];
                                if (!next)
                                    return;
                                root.shown = next.deviceId;
                                items.itemAt(row.index + step).forceActiveFocus(Qt.TabFocusReason);
                            }

                            Accessible.role: Accessible.ListItem
                            Accessible.name: modelData.label
                            Accessible.description: modelData.here === true ? "" : modelData.kind || ""
                            Accessible.selected: selected
                            Accessible.onPressAction: row.clicked()
                            width: rows.width
                            height: 44
                            padding: 0
                            underlined: true
                            Keys.onUpPressed: row.go(-1)
                            Keys.onDownPressed: row.go(1)

                            contentItem: RowLayout {
                                spacing: 10

                                IconTile {
                                    Layout.leftMargin: 10
                                    iconName: Models.Devices.computerIcons[row.modelData.deviceId] || "machines"
                                    tint: row.modelData.here === true ? KodosiTheme.accent : KodosiTheme.tileTeal
                                    size: 26
                                }
                                PlainLabel {
                                    Layout.fillWidth: true
                                    text: row.modelData.label
                                    color: row.modelData.online === true ? KodosiTheme.ink : KodosiTheme.inkMuted
                                    font.weight: Font.Medium
                                }
                                BreathingDot {
                                    Layout.rightMargin: 12
                                    visible: row.modelData.busy === "waking"
                                    color: KodosiTheme.glowOrange
                                }
                                KIcon {
                                    Layout.rightMargin: 12
                                    size: KodosiTheme.scaled(12)
                                    visible: row.modelData.online !== true && row.modelData.busy !== "waking"
                                    name: row.modelData.away === "asleep" ? "asleep" : "offline"
                                    color: KodosiTheme.inkFaint
                                }
                            }
                            radius: KodosiTheme.radiusLg
                            fill: KodosiTheme.alpha(KodosiTheme.ink, !row.selected && row.hovered ? 0.06 : 0)

                            onClicked: root.shown = modelData.deviceId
                        }
                    }
                }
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

                    RowLayout {
                        Layout.fillWidth: true
                        Layout.leftMargin: 22
                        Layout.rightMargin: 22
                        spacing: 14

                        IconTile {
                            iconName: Models.Devices.computerIcons[root.machine.deviceId || ""] || "machines"
                            tint: root.own ? KodosiTheme.accent : KodosiTheme.tileTeal
                            size: 44
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2

                            PlainLabel {
                                Layout.fillWidth: true
                                text: root.machine.label || ""
                                font.pixelSize: KodosiTheme.fontTitle
                                font.weight: Font.DemiBold
                            }
                            Footnote {
                                Layout.fillWidth: true
                                visible: text.length > 0
                                text: root.machine.kind || ""
                            }
                        }
                        BreathingDot {
                            visible: !!root.machine.busy
                            color: KodosiTheme.glowOrange
                        }
                        Footnote {
                            visible: !!root.machine.busy
                            text: root.machine.busy === "testing" ? qsTr("Checking…") : qsTr("Waking…")
                        }
                        KButton {
                            text: qsTr("Wake")
                            variant: KButton.Primary
                            visible: !root.machine.busy && root.machine.canWake === true && Models.Account.ready

                            onClicked: Models.Devices.wake(root.machine.deviceId)
                        }
                        KButton {
                            text: qsTr("Sleep…")
                            visible: root.canSleep

                            onClicked: sleep.ask()
                        }
                    }
                    ProblemNote {
                        Layout.fillWidth: true
                        Layout.leftMargin: 22
                        Layout.rightMargin: 22
                        text: root.machine.problem || ""
                    }
                    ListGroup {
                        Layout.fillWidth: true
                        Layout.leftMargin: 22
                        Layout.rightMargin: 22
                        visible: root.keepAwake.length > 0 || root.wake.length > 0

                        ListRow {
                            visible: root.keepAwake.length > 0
                            iconName: "awake"
                            tint: KodosiTheme.tileOrange
                            title: qsTr("Stay awake")
                            subtitle: root.keepAwake === "always" ? qsTr("On battery, only while agents work.") : ""
                            wholeSubtitle: true

                            SegmentedPill {
                                compact: true
                                enabled: root.own || root.canSleep
                                options: [
                                    { value: "agents", label: qsTr("While agents work") },
                                    { value: "always", label: qsTr("Always") },
                                    { value: "never", label: qsTr("Never") }
                                ]
                                currentValue: root.keepAwake
                                onActivated: value => {
                                    if (root.own)
                                        Models.Devices.setKeepAwake(value);
                                    else
                                        Models.Devices.setKeepAwake(value, root.machine.deviceId);
                                }
                            }
                        }
                        ListRow {
                            visible: root.wake.length > 0
                            iconName: "alarm"
                            tint: KodosiTheme.tileTeal
                            title: qsTr("Wake from sleep")
                            subtitle: root.wake === "blocked" ? root.machine.note || "" : ""
                            wholeSubtitle: true

                            StatusSign {
                                session: root.wake === "tested" ? Models.Sessions.signNamed("done")
                                    : root.wake === "blocked" ? Models.Sessions.signNamed("failed") : null
                            }
                            KButton {
                                compact: true
                                text: qsTr("Check…")
                                visible: root.canSleep && root.machine.canTest === true

                                onClicked: testWake.ask()
                            }
                        }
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
