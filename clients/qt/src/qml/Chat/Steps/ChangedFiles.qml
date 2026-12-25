pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

/// The files that an agent changed. One file shows its lines, more files are a list with a filter.
Column {
    id: root

    signal held

    required property var files
    required property Look look
    property string targetKey: ""
    property string query: ""
    property string scope: ""
    property string openPath: ""
    readonly property var scopes: {
        const counts = new Map()
        for (const file of files) {
            if (file.topDir)
                counts.set(file.topDir, (counts.get(file.topDir) || 0) + 1)
        }
        return [...counts].slice(0, 6).map(([dir, count]) => ({ dir: dir, words: dir + " (" + count + ")" }))
    }
    readonly property var filtered: {
        const needle = query.trim().toLowerCase()
        return files.filter(file => (targetKey && (file.id || file.path) === targetKey)
            || ((!scope || file.topDir === scope) && (!needle || (file.path || "").toLowerCase().includes(needle))))
    }

    spacing: 6
    onTargetKeyChanged: showTarget()
    Component.onCompleted: showTarget()
    function showTarget(): void {
        if (targetKey)
            openPath = targetKey
    }

    Loader {
        active: root.files.length === 1
        visible: active
        width: root.width
        sourceComponent: Column {
            id: single

            readonly property var file: root.files[0]

            spacing: 4

            Row {
                spacing: 6

                Caption {
                    text: single.file.path || ""
                    color: root.look.inkMuted
                    font.family: "monospace"
                    elide: Text.ElideMiddle
                }
                ChangeCount {
                    added: single.file.added ?? 0
                    removed: single.file.removed ?? 0
                    look: root.look
                }
            }
            ChangeLines {
                width: parent.width
                lines: single.file.lines || []
                more: single.file.more === true
                look: root.look
            }
        }
    }
    Loader {
        active: root.files.length > 1
        visible: active
        width: root.width
        sourceComponent: Item {
            implicitHeight: several.implicitHeight

            Rectangle {
                x: 2
                width: 1
                height: several.implicitHeight
                color: root.look.hairline
            }
            Column {
                id: several

                x: 12
                width: parent.width - 12
                spacing: 6

                KTextField {
                    visible: root.files.length > 8
                    width: parent.width
                    compact: true
                    placeholderText: qsTr("Filter %n files", "", root.files.length)
                    onTextChanged: root.query = text
                }
                FolderKeys {
                    visible: root.scopes.length > 1
                    width: Math.min(parent.width, implicitWidth)
                    folders: [{ dir: "", words: qsTr("All %1").arg(root.files.length) }, ...root.scopes]
                    scope: root.scope
                    look: root.look
                    onPicked: folder => root.scope = folder
                }
                ListView {
                    id: list

                    function showTarget(): void {
                        const index = root.filtered.findIndex(file => root.targetKey && (file.id || file.path) === root.targetKey)
                        if (index >= 0) {
                            forceLayout()
                            positionViewAtIndex(index, ListView.Beginning)
                        }
                    }

                    width: parent.width
                    height: Math.min(220, contentHeight)
                    clip: true
                    boundsBehavior: Flickable.StopAtBounds
                    model: root.filtered
                    Component.onCompleted: Qt.callLater(showTarget)
                    ScrollBar.vertical: KScrollBar {}

                    Connections {
                        target: root
                        function onTargetKeyChanged() { Qt.callLater(list.showTarget) }
                    }
                    delegate: ChangedFileRow {
                        required property var modelData
                        readonly property string key: modelData.id || modelData.path || ""

                        width: ListView.view.width
                        file: modelData
                        open: root.openPath === key
                        look: root.look
                        onToggled: {
                            root.held()
                            root.openPath = open ? "" : key
                        }
                    }
                }
            }
        }
    }
}
