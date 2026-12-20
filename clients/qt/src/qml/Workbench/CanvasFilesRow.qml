pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Templates as T
import Kodosi.Models 1.0 as Models

/// The row of a canvas's files: the key for the grid of all files, a tab for each file from the last one
/// shown to the first, and the plus that adds a file.
RowLayout {
    id: root

    required property string sessionId
    required property var files
    required property string currentKey
    required property bool shelf
    required property bool canControl

    signal menuRequested(file: var, source: Item, position: point)

    spacing: 4

    AbstractButton {
        id: all

        Layout.preferredHeight: 24
        implicitWidth: 26
        hoverEnabled: true
        objectName: "canvas.files.all"
        Accessible.id: objectName
        Accessible.name: qsTr("All files")
        Accessible.selected: root.shelf
        ToolTip.text: Accessible.name
        ToolTip.visible: hovered
        ToolTip.delay: Tip.delay
        contentItem: Item {
            KIcon {
                anchors.centerIn: parent
                width: KodosiTheme.scaled(12)
                height: KodosiTheme.scaled(12)
                name: "grid"
                color: root.shelf || all.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
            }
        }
        background: Raised { radius: KodosiTheme.radiusXs; visible: root.shelf }
        onClicked: Models.Canvas.showShelf(root.sessionId, !root.shelf)
    }
    Flickable {
        id: tabsArea

        Layout.fillWidth: true
        Layout.minimumWidth: 0
        Layout.preferredWidth: contentWidth
        Layout.maximumWidth: contentWidth
        Layout.preferredHeight: 26
        contentWidth: tabs.implicitWidth
        clip: true
        boundsBehavior: Flickable.StopAtBounds

        WheelHandler {
            onWheel: event => {
                const step = event.pixelDelta.x || event.pixelDelta.y || (event.angleDelta.x || event.angleDelta.y) / 2;
                tabsArea.contentX = Math.max(0, Math.min(tabsArea.contentWidth - tabsArea.width, tabsArea.contentX - step));
            }
        }
        Row {
            id: tabs

            anchors.verticalCenter: parent.verticalCenter
            spacing: 2

            Repeater {
                model: root.files.slice().reverse()

                AbstractButton {
                    id: tab

                    required property var modelData
                    readonly property bool selected: !root.shelf && modelData.key === root.currentKey
                    readonly property bool fresh: !selected && Models.Canvas.revision >= 0
                        && Models.Canvas.isNew(root.sessionId, modelData.key)
                    readonly property bool closing: selected || hovered || activeFocus || removeKey.activeFocus

                    function keepInView(): void {
                        if (selected || activeFocus)
                            Qt.callLater(() => {
                                tabs.forceLayout();
                                tabsArea.positionViewAtChild(tab, Flickable.Contain);
                            });
                    }

                    height: 24
                    implicitWidth: Math.min(220, tabRow.implicitWidth + 34)
                    hoverEnabled: true
                    objectName: "canvas.file." + modelData.key
                    Accessible.id: objectName
                    Accessible.name: modelData.name
                    Accessible.role: Accessible.PageTab
                    Accessible.selected: selected
                    ToolTip.text: modelData.missing === true ? qsTr("%1 is missing").arg(modelData.key) : modelData.key
                    ToolTip.visible: hovered
                    ToolTip.delay: Tip.delay

                    contentItem: Item {
                        RowLayout {
                            id: tabRow

                            x: 7
                            width: Math.min(implicitWidth, tab.width - 34)
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 5

                            KIcon {
                                Layout.preferredWidth: KodosiTheme.scaled(12)
                                Layout.preferredHeight: KodosiTheme.scaled(12)
                                name: FileKinds.glyph(tab.modelData.kind)
                                solid: tab.selected
                                color: tab.selected ? KodosiTheme.accentStrong : KodosiTheme.inkFaint
                            }
                            PlainLabel {
                                Layout.fillWidth: true
                                text: tab.modelData.name
                                color: tab.modelData.missing === true ? KodosiTheme.inkFaint
                                    : tab.selected || tab.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                                font.pixelSize: KodosiTheme.fontFootnote
                                font.weight: Font.Medium
                                elide: Text.ElideMiddle
                            }
                        }
                    }
                    background: Item {
                        Raised { anchors.fill: parent; radius: KodosiTheme.radiusXs; visible: tab.selected }
                        Rectangle {
                            anchors.fill: parent
                            radius: KodosiTheme.radiusXs
                            color: "transparent"
                            border.width: tab.visualFocus ? 1.5 : 0
                            border.color: KodosiTheme.accentStrong
                        }
                        BreathingDot { x: 2; y: 2; size: 6; color: KodosiTheme.glowOrange; visible: tab.fresh }
                    }
                    onClicked: Models.Canvas.pick(root.sessionId, modelData.key)
                    T.ContextMenu.onRequested: position => root.menuRequested(tab.modelData, tab, position)
                    onSelectedChanged: keepInView()
                    onActiveFocusChanged: keepInView()
                    Component.onCompleted: keepInView()

                    RemoveKey {
                        id: removeKey

                        z: 2
                        anchors.right: parent.right
                        anchors.rightMargin: 5
                        anchors.verticalCenter: parent.verticalCenter
                        size: 16
                        visible: tab.closing
                        objectName: "canvas.remove." + tab.modelData.key
                        onClicked: Models.Canvas.remove(root.sessionId, tab.modelData.key)
                    }
                }
            }
        }
    }
    KIconButton {
        visible: root.canControl
        glyph: "add"
        size: 26
        objectName: "canvas.files.add"
        Accessible.id: objectName
        Accessible.name: qsTr("Add a file…")
        onClicked: Models.DesktopFiles.requestFiles(root.sessionId)
    }
    Item { Layout.fillWidth: true }
}
