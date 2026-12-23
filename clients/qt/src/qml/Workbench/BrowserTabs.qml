pragma ComponentBehavior: Bound
pragma Translator: "CanvasBrowser"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property var tabs
    /// The picture of each tab, by its id.
    required property var icons

    signal chosen(string id)
    signal closed(string id)
    signal added()

    function titleOf(tab: var): string {
        if (tab.address.length === 0 || tab.address === "about:blank")
            return qsTr("New tab");
        if (tab.title.length > 0 && tab.title !== tab.address)
            return tab.title;
        try {
            return new URL(tab.address).hostname || tab.address;
        } catch (error) {
            return tab.address;
        }
    }

    Flickable {
        id: tabsArea

        x: 6
        width: Math.max(0, Math.min(contentWidth, root.width - x - newTab.width - 10))
        height: 26
        anchors.verticalCenter: parent.verticalCenter
        contentWidth: tabRow.implicitWidth
        clip: true
        boundsBehavior: Flickable.StopAtBounds

        WheelHandler {
            onWheel: event => {
                const step = event.pixelDelta.x || event.pixelDelta.y || (event.angleDelta.x || event.angleDelta.y) / 2;
                tabsArea.contentX = Math.max(0, Math.min(tabsArea.contentWidth - tabsArea.width, tabsArea.contentX - step));
            }
        }
        Row {
            id: tabRow

            anchors.verticalCenter: parent.verticalCenter
            spacing: 2
            Accessible.role: Accessible.PageTabList
            Accessible.name: qsTr("Tabs")

            add: Transition {
                NumberAnimation { property: "opacity"; from: 0; to: 1; duration: KodosiTheme.motionFade; easing.type: Easing.OutCubic }
                NumberAnimation { property: "scale"; from: 0.9; to: 1; duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic }
            }

            Repeater {
                id: tabList

                model: Models.KeyedList { values: root.tabs }

                KKey {
                    id: tab

                    required property var modelData
                    required property int index
                    readonly property bool selected: modelData.active
                    readonly property string title: root.titleOf(modelData)
                    readonly property string favicon: root.icons[modelData.id] || ""

                    function keepInView(): void {
                        if (selected || activeFocus || close.activeFocus)
                            Qt.callLater(() => {
                                tabRow.forceLayout();
                                tabsArea.positionViewAtChild(tab, Flickable.Contain);
                            });
                    }

                    height: 24
                    implicitWidth: Math.max(80, Math.min(200, tabContent.implicitWidth + 34))
                    focusPolicy: Qt.TabFocus
                    tip: !close.hovered ? modelData.address : ""
                    Accessible.name: title
                    Accessible.role: Accessible.PageTab
                    Accessible.selected: selected
                    Keys.onReturnPressed: clicked()
                    Keys.onEnterPressed: clicked()

                    contentItem: Item {
                        RowLayout {
                            id: tabContent

                            x: 8
                            width: tab.width - 34
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 6

                            Item {
                                Layout.preferredWidth: 14
                                Layout.preferredHeight: 14
                                visible: tab.modelData.loading || tab.favicon.length > 0

                                Spinner {
                                    anchors.centerIn: parent
                                    size: 10
                                    visible: tab.modelData.loading
                                }
                                Image {
                                    anchors.fill: parent
                                    visible: !tab.modelData.loading
                                    source: tab.favicon
                                    sourceSize: Qt.size(28, 28)
                                    smooth: true
                                }
                            }
                            Footnote {
                                Layout.fillWidth: true
                                text: tab.title
                                color: tab.selected || tab.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                                font.weight: Font.Medium
                            }
                        }
                    }
                    background: Item {
                        Raised {
                            anchors.fill: parent
                            radius: KodosiTheme.radiusXs
                            opacity: tab.selected ? 1 : 0
                            visible: opacity > 0

                            Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                        }
                    }
                    onClicked: root.chosen(modelData.id)
                    onSelectedChanged: keepInView()
                    onActiveFocusChanged: keepInView()
                    onXChanged: keepInView()
                    onWidthChanged: keepInView()
                    Component.onCompleted: keepInView()
                    T.ContextMenu.onRequested: position => {
                        tabMenu.tabId = modelData.id;
                        tabMenu.popupFor(tab, position);
                    }

                    RemoveKey {
                        id: close

                        z: 2
                        anchors.right: parent.right
                        anchors.rightMargin: 5
                        anchors.verticalCenter: parent.verticalCenter
                        size: 16
                        focusPolicy: Qt.TabFocus
                        visible: tab.selected || tab.hovered || tab.activeFocus || activeFocus
                        Accessible.name: qsTr("Close tab")
                        onClicked: {
                            if (visualFocus)
                                (tabList.itemAt(tab.index + 1) ?? tabList.itemAt(tab.index - 1) ?? newTab).forceActiveFocus(Qt.TabFocusReason);
                            root.closed(tab.modelData.id);
                        }
                        onActiveFocusChanged: tab.keepInView()
                    }
                }
            }
        }
    }
    KIconButton {
        id: newTab

        x: tabsArea.x + tabsArea.width + 4
        anchors.verticalCenter: parent.verticalCenter
        glyph: "add"
        size: 26
        Accessible.name: qsTr("New tab")
        onClicked: root.added()
    }
    KMenu {
        id: tabMenu

        property string tabId: ""

        KMenuItem {
            text: qsTr("Close tab")
            iconName: "close"
            onTriggered: root.closed(tabMenu.tabId)
        }
    }
}
