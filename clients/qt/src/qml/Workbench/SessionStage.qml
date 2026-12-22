pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

/// The open sessions side by side, or the selected one alone.
Item {
    id: root

    property bool interactionEnabled: true
    readonly property int count: Models.DesktopState.stagedSessionIds.length
    readonly property bool focusMode: Models.DesktopState.stageLayoutMode === Models.DesktopState.Focus
    readonly property string countText: qsTr("%n sessions", "", count)
    readonly property string scrollHint: stage.contentHeight > stage.height ? qsTr("Scroll for more sessions") : ""

    signal inspectSessionRequested(string sessionId)
    signal shareSessionRequested(string sessionId)
    signal resumeRequested()
    signal keysGiven()

    /// The selected session takes the keyboard, because the person picked it or because nothing else has it.
    function takeKeys(): void {
        Qt.callLater(keysGiven);
    }
    /// A session came to the front by itself. Someone who writes to Dosi beside it keeps the keyboard.
    function offerKeys(): void {
        Qt.callLater(giveFreeKeys);
    }
    function giveFreeKeys(): void {
        if (!Models.DesktopState.dosiTakesKeys)
            keysGiven();
    }
    function focusLauncher(): bool {
        return count === 0 && overview.focusLauncher();
    }

    Accessible.role: Accessible.Pane
    Accessible.name: qsTr("Session stage, %1").arg(countText)
    Accessible.description: scrollHint

    onFocusModeChanged: offerKeys()
    onInteractionEnabledChanged: offerKeys()

    Connections {
        function onSelectedSessionIdChanged() {
            root.offerKeys();
        }

        target: Models.DesktopState
    }
    Binding {
        target: Models.SessionTiling
        property: "viewport"
        value: Qt.size(stage.width, stage.height)
    }
    Flickable {
        id: stage

        anchors.fill: parent
        anchors.margins: 6
        visible: root.count > 0 && !overview.pending
        clip: true
        contentWidth: width
        contentHeight: Models.SessionTiling.contentHeight
        boundsBehavior: Flickable.StopAtBounds
        Accessible.role: Accessible.Pane
        Accessible.name: qsTr("Session grid, %1").arg(root.countText)
        Accessible.description: root.scrollHint
        ScrollBar.vertical: KScrollBar {
            parent: root
            anchors.top: stage.top
            anchors.right: parent.right
            anchors.bottom: stage.bottom
            prominent: true
            visible: size < 1
            Accessible.name: qsTr("Session grid scroll bar")
            Accessible.ignored: !visible
        }

        Repeater {
            model: Models.SessionTiling

            delegate: Models.AccessibilityScope {
                id: entry

                required property var modelData

                x: modelData.place.x
                y: modelData.place.y
                width: modelData.place.width
                height: modelData.place.height
                visible: modelData.shown
                suppressed: !root.interactionEnabled || !visible

                Loader {
                    anchors.fill: parent
                    sourceComponent: entry.modelData.sessionId.length > 0 ? session : divider
                }
                Component {
                    id: session

                    CanvasStage {
                        id: pair

                        look: tile.look
                        chatting: tile.chatting
                        always: root.focusMode || root.count === 1
                        zoomedSession: tile.zoomed
                        canvasSession: root.visible && Models.DesktopState.canvasSessionId === tile.sessionId ? tile.session : null
                        wide: Models.DesktopState.canvasWide
                        chosenWidth: Models.DesktopState.canvasWidth
                        onHideRequested: Models.AppState.closeCanvas(tile.sessionId)
                        onWideChosen: chosen => Models.DesktopState.canvasWide = chosen
                        onWidthChosen: chosen => Models.DesktopState.canvasWidth = chosen
                        onAsked: tile.forceTerminalFocus()
                        onInspectSessionRequested: sessionId => root.inspectSessionRequested(sessionId)
                        onShareSessionRequested: sessionId => root.shareSessionRequested(sessionId)
                        onCloseRequested: tile.requestClose()
                        onFindRequested: tile.findInChat()

                        SessionTile {
                            id: tile

                            anchors.fill: parent
                            sessionId: entry.modelData.sessionId
                            joined: pair.joined
                            canvasOpen: pair.open
                            interactionEnabled: root.interactionEnabled && entry.modelData.shown && !pair.zoomed
                            accessibilitySuppressed: !entry.modelData.shown
                            zoomed: root.focusMode && active
                            onInspectSessionRequested: sessionId => root.inspectSessionRequested(sessionId)
                            onShareSessionRequested: sessionId => root.shareSessionRequested(sessionId)
                            onCanvasRequested: section => Models.AppState.openCanvas(sessionId, section)
                            Component.onCompleted: root.offerKeys()
                        }
                        Connections {
                            function onKeysGiven() {
                                tile.forceTerminalFocus();
                            }

                            target: root
                        }
                    }
                }
                Component {
                    id: divider

                    SessionDivider {
                        enabled: root.interactionEnabled
                        divider: entry.modelData
                    }
                }
            }
        }
    }
    StageOverview {
        id: overview

        anchors.fill: stage
        visible: !stage.visible
        onResumeRequested: root.resumeRequested()
    }
}
