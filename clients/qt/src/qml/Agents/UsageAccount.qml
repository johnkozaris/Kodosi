pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// An account of an agent with what it used of its limits. A press starts the agent with it.
KKey {
    id: root

    required property var modelData
    required property string agent
    /// The times that the limits are for, beside each other, each so wide.
    required property var periods
    required property real column
    /// The models that have limits of their own, below each other.
    required property var scopes
    required property double now
    readonly property bool grouped: scopes.length > 0
    readonly property var usage: modelData.usage ?? null
    readonly property bool stale: !!usage && now - usage.readAtMs > 60000

    height: grouped ? gauges.implicitHeight + 36 : periods.length > 0 ? 50 : 38
    tip: modelData.identity || modelData.title
    underlined: true
    Accessible.name: [modelData.title, Models.Agents.label(agent)]
        .concat(usage ? usage.limits.map(limit => Models.Launcher.spokenWithReset(limit, now)) : []).join(", ")
    Accessible.description: qsTr("Opens the launcher with this account")
    Keys.onReturnPressed: clicked()
    Keys.onEnterPressed: clicked()

    radius: KodosiTheme.radiusSm
    fill: hovered || visualFocus ? KodosiTheme.mix(KodosiTheme.lifted, KodosiTheme.ink, 0.06) : "transparent"
    contentItem: Item {
        opacity: root.stale ? 0.55 : 1

        Row {
            x: 8
            y: root.grouped ? 6 : (parent.height - height) / 2
            spacing: 9

            AccountMark {
                anchors.verticalCenter: parent.verticalCenter
                initial: root.modelData.title.charAt(0)
                key: root.modelData.key
                signedIn: true
                tint: Identity.accountTint(root.agent, root.modelData.place)
                size: 20
            }
            PlainLabel {
                anchors.verticalCenter: parent.verticalCenter
                width: root.width - 16 - 29 - Math.max(1, root.periods.length) * root.column - 10
                text: root.modelData.title
                font.weight: Font.Medium
                elide: Text.ElideMiddle
            }
        }
        Row {
            anchors.right: parent.right
            anchors.rightMargin: 8
            y: 6

            Repeater {
                model: root.grouped ? root.periods : []

                Caption {
                    required property var modelData

                    width: root.column
                    height: 20
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                    text: modelData.period
                }
            }
        }
        Column {
            id: gauges

            x: 8
            y: root.grouped ? 30 : (parent.height - height) / 2
            width: parent.width - 16
            spacing: 4

            Repeater {
                model: root.grouped ? root.scopes : [""]

                Item {
                    id: line

                    required property string modelData

                    width: gauges.width
                    height: Math.max(label.implicitHeight, dials.height)

                    Footnote {
                        id: label

                        anchors.verticalCenter: parent.verticalCenter
                        width: parent.width - dials.width - 8
                        text: line.modelData
                        wraps: true
                    }
                    Row {
                        id: dials

                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter

                        Repeater {
                            model: root.periods.length ? root.periods : [null]

                            UsageGauge {
                                required property var modelData

                                width: root.column
                                usage: root.usage
                                loading: root.modelData.pending
                                period: modelData
                                scope: line.modelData
                                now: root.now
                            }
                        }
                    }
                }
            }
        }
    }
}
