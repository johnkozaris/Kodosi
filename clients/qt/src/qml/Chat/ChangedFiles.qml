pragma ComponentBehavior: Bound
pragma Translator: "ChatWork"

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

                PlainLabel {
                    text: single.file.path || ""
                    color: root.look.inkMuted
                    font.family: "monospace"
                    font.pixelSize: KodosiTheme.fontCaption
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
                Well {
                    visible: root.scopes.length > 1
                    width: Math.min(parent.width, scopeRow.implicitWidth + 6)
                    height: scopeRow.implicitHeight + 6
                    radius: height / 2
                    look: root.look

                    Flickable {
                        anchors.fill: parent
                        anchors.margins: 3
                        contentWidth: scopeRow.implicitWidth
                        contentHeight: scopeRow.implicitHeight
                        flickableDirection: Flickable.HorizontalFlick
                        boundsBehavior: Flickable.StopAtBounds
                        clip: true

                        Row {
                            id: scopeRow

                            spacing: 2

                            Repeater {
                                model: [{ dir: "", words: qsTr("All %1").arg(root.files.length) }, ...root.scopes]

                                KKey {
                                    id: place

                                    required property var modelData
                                    readonly property bool active: root.scope === modelData.dir

                                    horizontalPadding: 8
                                    implicitHeight: KodosiTheme.scaled(22)
                                    radius: height / 2
                                    focusInk: root.look.accentStrong
                                    text: modelData.words
                                    onClicked: root.scope = modelData.dir
                                    background: Raised {
                                        visible: place.active
                                        radius: height / 2
                                        look: root.look
                                        fill: root.look.raised
                                    }
                                    contentItem: PlainLabel {
                                        verticalAlignment: Text.AlignVCenter
                                        text: place.text
                                        color: place.active ? root.look.ink : root.look.inkFaint
                                        font.pixelSize: KodosiTheme.fontCaption
                                    }
                                }
                            }
                        }
                    }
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
                    delegate: Column {
                        id: row

                        required property var modelData
                        readonly property string key: modelData.id || modelData.path || ""
                        readonly property bool expanded: root.openPath === key

                        width: ListView.view.width
                        spacing: 4

                        KKey {
                            id: rowKey

                            width: parent.width
                            implicitHeight: KodosiTheme.scaled(26)
                            focusInk: root.look.accentStrong
                            text: row.modelData.path || ""
                            onClicked: {
                                root.held()
                                root.openPath = row.expanded ? "" : row.key
                            }
                            background: Rectangle {
                                radius: KodosiTheme.radiusXs
                                color: row.expanded || rowKey.hovered ? root.look.raised : "transparent"
                            }
                            contentItem: RowLayout {
                                spacing: 6

                                PlainLabel {
                                    Layout.fillWidth: true
                                    text: rowKey.text
                                    color: root.look.ink
                                    font.family: "monospace"
                                    font.pixelSize: KodosiTheme.fontCaption
                                    elide: Text.ElideLeft
                                }
                                ChangeCount {
                                    added: row.modelData.added ?? 0
                                    removed: row.modelData.removed ?? 0
                                    look: root.look
                                }
                            }
                        }
                        Loader {
                            active: row.expanded && (row.modelData.lines || []).length > 0
                            visible: active
                            width: parent.width
                            sourceComponent: ChangeLines {
                                lines: row.modelData.lines
                                more: row.modelData.more === true
                                look: root.look
                            }
                        }
                    }
                }
            }
        }
    }
}
