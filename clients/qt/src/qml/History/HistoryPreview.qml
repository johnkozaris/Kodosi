pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// What was said in the saved conversation that somebody picked.
ListView {
    id: root

    readonly property var history: Models.ConversationHistory
    /// The long messages and the steps that stand there in full.
    property var expanded: new Set()

    function toggle(index: int): void {
        const next = new Set(expanded);
        if (!next.delete(index))
            next.add(index);
        expanded = next;
    }

    clip: true
    spacing: 16
    model: history.entries
    ScrollBar.vertical: KScrollBar {}

    Connections {
        target: Models.ConversationHistory

        function onEntriesChanged() {
            root.expanded = new Set();
            root.positionViewAtBeginning();
        }
    }

    delegate: RowLayout {
        id: entry

        required property var modelData
        required property int index
        readonly property bool expanded: root.expanded.has(index)
        readonly property string content: modelData.content || ""
        readonly property bool own: modelData.role === "user"
        readonly property bool tool: modelData.role === "tool_use"
        readonly property bool said: modelData.role === "assistant"

        width: root.width
        spacing: 10

        AgentMark { Layout.alignment: Qt.AlignTop; visible: !entry.own; program: root.history.provider; size: 22; asleep: entry.tool }
        Item { visible: entry.own; Layout.fillWidth: true; Layout.minimumWidth: 60 }
        Rectangle {
            Layout.fillWidth: !entry.own
            Layout.maximumWidth: entry.own ? root.width * 0.72 : -1
            implicitWidth: bubble.implicitWidth + (entry.own ? 24 : 0)
            implicitHeight: bubble.implicitHeight + (entry.own ? 16 : 0)
            radius: 16
            color: entry.own ? KodosiTheme.accentSoft : "transparent"

            ColumnLayout {
                id: bubble

                anchors.fill: parent
                anchors.margins: entry.own ? 12 : 0
                anchors.topMargin: entry.own ? 8 : 0
                anchors.bottomMargin: entry.own ? 8 : 0
                spacing: 6

                AgentProse {
                    Layout.fillWidth: true
                    visible: entry.said
                    rows: entry.said ? Models.ConversationHistory.prose(entry.index) : null
                }
                KReadOnlyText {
                    Layout.fillWidth: true
                    text: entry.expanded || entry.content.length <= 2000 ? entry.content : entry.content.slice(0, 2000) + "…"
                    visible: entry.own || entry.expanded
                    font.family: entry.tool ? "monospace" : Application.font.family
                    color: entry.tool ? KodosiTheme.inkMuted : KodosiTheme.ink
                }
                KButton {
                    compact: true
                    variant: KButton.Ghost
                    text: entry.expanded ? qsTr("Show less") : entry.tool ? qsTr("Show tool output") : qsTr("Show more")
                    visible: entry.tool || (entry.own && entry.content.length > 2000)
                    onClicked: root.toggle(entry.index)
                }
            }
        }
    }
    footer: ShimmerText {
        visible: root.history.busy
        text: qsTr("Reading")
        active: visible
        color: KodosiTheme.inkMuted
        font.pixelSize: KodosiTheme.fontFootnote
    }
}
