pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The computers of a person to choose from.
Well {
    id: root

    required property var machines
    required property int index

    signal chosen(deviceId: string)

    implicitHeight: rows.implicitHeight + 12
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
        width: root.width - 12
        spacing: 2

        Repeater {
            id: items

            model: root.machines

            KKey {
                id: row

                required property var modelData
                required property int index
                readonly property bool selected: index === root.index

                function go(step: int): void {
                    const next = root.machines[index + step];
                    if (!next)
                        return;
                    root.chosen(next.deviceId);
                    items.itemAt(index + step).forceActiveFocus(Qt.TabFocusReason);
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

                onClicked: root.chosen(modelData.deviceId)
            }
        }
    }
}
