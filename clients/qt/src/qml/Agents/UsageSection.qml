pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// An agent in the list of plan limits: what its limits are for, and its accounts.
Column {
    id: root

    required property var modelData
    required property int index
    required property double now
    readonly property real column: 44
    readonly property var windows: modelData.windows
    /// Each model has limits of its own, so an account has a line for each model.
    readonly property bool grouped: windows.length > 0 && windows.every(entry => entry.scope && entry.minutes)
    readonly property var scopes: grouped
        ? windows.map(entry => entry.scope).filter((name, i, names) => names.indexOf(name) === i).sort() : []
    readonly property var periods: grouped
        ? windows.filter((entry, index) => windows.findIndex(other => other.minutes === entry.minutes) === index)
        : windows

    signal startRequested(account: string)

    Item {
        visible: root.index > 0
        x: 8
        width: parent.width - 16
        height: 9

        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            height: 1
            color: KodosiTheme.hairline
        }
    }
    Item {
        width: parent.width
        height: !root.grouped && root.windows.some(entry => entry.scope && entry.minutes) ? 36 : 24

        Row {
            x: 8
            anchors.verticalCenter: parent.verticalCenter
            spacing: 8

            AgentMark {
                anchors.verticalCenter: parent.verticalCenter
                program: root.modelData.agent
                size: 15
            }
            Caption {
                anchors.verticalCenter: parent.verticalCenter
                text: Models.Agents.label(root.modelData.agent)
                color: KodosiTheme.inkMuted
                font.weight: Font.Medium
            }
        }
        Row {
            anchors.right: parent.right
            anchors.rightMargin: 8
            anchors.verticalCenter: parent.verticalCenter

            Repeater {
                model: root.grouped ? [] : root.windows

                Caption {
                    required property var modelData

                    width: root.column
                    horizontalAlignment: Text.AlignHCenter
                    text: modelData.scope && modelData.minutes ? modelData.scope + "\n" + modelData.period : modelData.window
                    maximumLineCount: 2
                    Accessible.name: modelData.window
                    fontSizeMode: Text.HorizontalFit
                    minimumPixelSize: Math.round(KodosiTheme.fontCaption * 0.8)
                }
            }
        }
    }
    Repeater {
        model: root.modelData.rows

        UsageAccount {
            width: root.width
            agent: root.modelData.agent
            periods: root.periods
            column: root.column
            scopes: root.scopes
            now: root.now
            onClicked: root.startRequested(modelData.name)
        }
    }
}
