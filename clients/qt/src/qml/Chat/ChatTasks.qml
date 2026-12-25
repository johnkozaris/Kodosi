pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// The agent's own list of tasks.
ChatActivitySection {
    id: root

    readonly property int done: list.filter(task => task.state === "done").length
    readonly property var current: list.find(task => task.state === "working") || list.find(task => task.state === "pending") || null

    title: qsTr("Tasks: %1 of %2 done").arg(done).arg(list.length)
    hint: open ? qsTr("Hide the tasks") : qsTr("Show the tasks")
    summary: RowLayout {
        spacing: 7

        KIcon {
            size: KodosiTheme.scaled(11)
            name: "tasks"
            color: root.look.inkMuted
        }
        Caption {
            text: root.done + "/" + root.list.length
            color: root.look.inkMuted
            font.family: "monospace"
        }
        RollingText {
            Layout.fillWidth: true
            visible: !root.open && root.current !== null
            text: root.current ? root.current.text : ""
            color: root.look.ink
            font.pixelSize: KodosiTheme.fontFootnote
            elide: Text.ElideRight
        }
        Item {
            Layout.fillWidth: true
            visible: root.open || root.current === null
        }
        FoldTriangle { size: KodosiTheme.scaled(11); open: root.open; color: root.look.inkFaint }
    }
    Column {
        width: parent.width
        visible: root.open
        leftPadding: 2
        bottomPadding: 4
        spacing: 3

        Repeater {
            model: root.open ? root.list : []

            Row {
                id: task

                required property var modelData

                width: parent.width
                spacing: 7
                Accessible.role: Accessible.StaticText
                Accessible.name: modelData.state === "done" ? qsTr("Done") + ", " + modelData.text : modelData.text

                Item {
                    width: 12
                    height: 15

                    KIcon {
                        anchors.centerIn: parent
                        size: 12
                        visible: task.modelData.state === "done"
                        name: "check"
                        color: root.look.ready
                    }
                    Rectangle {
                        anchors.centerIn: parent
                        visible: task.modelData.state !== "done"
                        width: 7
                        height: 7
                        radius: 3.5
                        color: task.modelData.state === "working" ? root.look.ink : "transparent"
                        border.width: task.modelData.state === "working" ? 0 : 1.2
                        border.color: root.look.inkFaint
                    }
                }
                Footnote {
                    width: parent.width - 19
                    text: task.modelData.text
                    color: task.modelData.state === "working" ? root.look.ink : root.look.inkMuted
                    wraps: true
                }
            }
        }
    }
}
