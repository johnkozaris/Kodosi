pragma ComponentBehavior: Bound
pragma Translator: "ChatFacts"

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

/// How much of its memory, its limit and its money the conversation used.
ChatFactKey {
    id: root

    required property var facts
    /// There is room for the words beside the numbers.
    required property bool named
    readonly property var context: facts.context !== undefined ? { used: facts.context, level: facts.contextLevel || "normal" } : null
    readonly property var limit: facts.limit || null
    readonly property var credits: facts.credits || null
    readonly property string cost: facts.cost || ""
    readonly property string creditsWords: credits ? qsTr("AI credits: %1").arg(credits.spent) : ""
    readonly property real wordsWidth: contextShare.wordsWidth + limitShare.wordsWidth
    property double now: Date.now()

    visible: context !== null || limit !== null || cost.length > 0 || credits !== null
    Accessible.name: qsTr("Usage")
    Accessible.description: [context ? qsTr("Context: %1% used").arg(context.used) : "", limit ? limit.spoken || "" : "",
        cost || (context || limit ? "" : creditsWords)].filter(part => part.length > 0).join(", ")
    tip: open ? "" : qsTr("Usage")

    component Share: Row {
        id: share

        property var limit: null
        property string words: ""
        readonly property real wordsWidth: limit ? wordsLabel.implicitWidth - numberLabel.implicitWidth : 0
        readonly property color ink: limit?.level === "reached" ? root.look.danger : limit?.level === "near" ? root.look.caution : root.ink

        anchors.verticalCenter: parent?.verticalCenter
        visible: limit !== null
        spacing: 4

        UsageRing {
            anchors.verticalCenter: parent.verticalCenter
            width: 12
            height: 12
            look: root.look
            limit: share.limit
        }
        Footnote {
            id: wordsLabel

            anchors.verticalCenter: parent.verticalCenter
            visible: root.named
            text: share.words
            color: share.ink
            font.weight: Font.Medium
            font.features: { "tnum": 1 }
        }
        Footnote {
            id: numberLabel

            anchors.verticalCenter: parent.verticalCenter
            visible: !root.named
            text: qsTr("%1%").arg(share.limit?.used ?? 0)
            color: share.ink
            font.weight: Font.Medium
            font.features: { "tnum": 1 }
        }
    }
    component Line: Row {
        id: line

        property string title: ""
        property string detail: ""
        default property alias sign: signBox.data

        spacing: 10
        Accessible.role: Accessible.StaticText
        Accessible.name: detail.length > 0 ? title + ", " + detail : title

        Item {
            id: signBox

            anchors.verticalCenter: parent.verticalCenter
            width: 22
            height: 22
        }
        Column {
            anchors.verticalCenter: parent.verticalCenter
            spacing: 2

            Footnote {
                text: line.title
                color: root.look.ink
            }
            Caption {
                visible: text.length > 0
                text: line.detail
                color: root.look.inkMuted
                font.features: { "tnum": 1 }
            }
        }
    }
    component Coin: Rectangle {
        anchors.centerIn: parent
        width: 18
        height: 18
        radius: 9
        color: "transparent"
        border.width: 1.5
        border.color: root.look.inkMuted
    }

    marks: Row {
        anchors.verticalCenter: parent.verticalCenter
        spacing: 8

        Share {
            id: contextShare

            limit: root.context
            words: qsTr("%1% context").arg(root.context?.used ?? 0)
        }
        Share {
            id: limitShare

            limit: root.limit
            words: qsTr("%1 %2%").arg(root.limit?.window ?? "").arg(root.limit?.used ?? 0)
        }
        Footnote {
            anchors.verticalCenter: parent.verticalCenter
            visible: root.context === null && root.limit === null
            text: root.cost || root.creditsWords
            color: root.ink
            font.weight: Font.Medium
            font.features: { "tnum": 1 }
        }
    }
    menu: KPopover {
        parent: root
        y: -height - 6
        width: Math.max(240 + leftPadding + rightPadding, implicitWidth)
        padding: 14
        focus: true
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent
        onAboutToShow: root.now = Date.now()

        contentItem: Column {
            spacing: 12

            Line {
                visible: root.context !== null
                title: qsTr("Context: %1% used").arg(root.context?.used ?? 0)
                detail: root.facts.tokens || ""

                UsageRing {
                    anchors.centerIn: parent
                    width: 20
                    height: 20
                    lineWidth: 2.5
                    look: root.look
                    limit: root.context
                }
            }
            Repeater {
                model: root.facts.limits || []

                Line {
                    id: limitLine

                    required property var modelData
                    readonly property string resets: Models.Launcher.timeToReset(modelData, root.now)

                    title: modelData.spoken || ""
                    detail: resets.length > 0 ? qsTr("Resets in %1").arg(resets) : ""

                    UsageDial {
                        anchors.centerIn: parent
                        limit: limitLine.modelData
                        size: 22
                        look: root.look
                        Accessible.ignored: true
                    }
                }
            }
            Line {
                id: creditsLine

                readonly property bool limited: root.credits?.limit !== undefined

                visible: root.credits !== null
                title: root.creditsWords
                detail: limited ? qsTr("Limit for this conversation: %1").arg(root.credits.limit) : qsTr("This conversation")

                UsageRing {
                    anchors.centerIn: parent
                    visible: creditsLine.limited
                    width: 20
                    height: 20
                    lineWidth: 2.5
                    look: root.look
                    limit: creditsLine.limited ? root.credits : null
                }
                Coin {
                    visible: !creditsLine.limited

                    KIcon {
                        anchors.centerIn: parent
                        size: KodosiTheme.scaled(12)
                        name: "cost"
                        color: root.look.inkMuted
                    }
                }
            }
            Line {
                visible: root.cost.length > 0
                title: qsTr("This conversation")
                detail: root.cost

                Coin {
                    Caption {
                        anchors.centerIn: parent
                        text: "$"
                        color: root.look.inkMuted
                        font.weight: Font.DemiBold
                    }
                }
            }
        }
    }
}
