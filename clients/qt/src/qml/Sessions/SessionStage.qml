pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

/// The open sessions side by side, or the one in front alone.
Item {
    id: root

    property bool interactionEnabled: true
    readonly property int count: Models.Stage.staged.length
    readonly property bool focusMode: Models.Stage.mode === Models.Stage.Focus
    readonly property string countText: qsTr("%n sessions", "", count)
    /// The sessions of the last start may still come. Who types already means one of them, so nothing else takes the keyboard.
    readonly property bool pending: count === 0 && Models.Account.online
        && (Models.Account.state.step === "restoring" || Models.Stage.awaits && !Models.Sessions.listed)
    readonly property string scrollHint: stage.contentHeight > stage.height ? qsTr("Scroll for more sessions") : ""

    signal keysGiven()
    signal keysOffered()
    signal keysReturned()

    /// The selected session takes the keyboard, because the person picked it.
    function takeKeys(): void {
        Qt.callLater(keysGiven);
    }
    /// A session came to the front by itself. Someone who writes to Dosi beside it keeps the keyboard.
    function offerKeys(): void {
        Qt.callLater(giveFreeKeys);
    }
    function giveFreeKeys(): void {
        if (!Models.Workbench.dosiTakesKeys)
            keysOffered();
    }
    /// What had the keyboard is gone. It comes back to the selected session, and nobody picked the session by that.
    function returnKeys(): void {
        Qt.callLater(keysReturned);
    }
    function returnFreeKeys(): void {
        if (!Models.Workbench.dosiTakesKeys)
            keysReturned();
    }
    function focusLauncher(): bool {
        return (overview.item as StageOverview)?.focusLauncher() === true;
    }

    Accessible.role: Accessible.Pane
    Accessible.name: qsTr("Session stage, %1").arg(countText)
    Accessible.description: scrollHint

    onFocusModeChanged: offerKeys()
    onInteractionEnabledChanged: Qt.callLater(returnFreeKeys)

    Connections {
        function onSelectedChanged() {
            root.offerKeys();
        }

        target: Models.Stage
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
        visible: root.count > 0 && !root.pending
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
                        canvasSession: root.visible && Models.Stage.canvas === tile.sessionId ? tile.session : null
                        wide: Models.Stage.canvasWide
                        chosenWidth: Models.Stage.canvasWidth
                        onWideChosen: chosen => Models.Stage.canvasWide = chosen
                        onWidthChosen: chosen => Models.Stage.canvasWidth = chosen
                        onAsked: tile.forceTerminalFocus()

                        SessionTile {
                            id: tile

                            anchors.fill: parent
                            sessionId: entry.modelData.sessionId
                            joined: pair.joined
                            canvasOpen: pair.open
                            interactionEnabled: root.interactionEnabled && entry.modelData.shown && !pair.zoomed
                            accessibilitySuppressed: !entry.modelData.shown
                            zoomed: root.focusMode && entry.modelData.shown
                            Component.onCompleted: root.offerKeys()
                        }
                        Connections {
                            function onKeysGiven() {
                                tile.forceTerminalFocus();
                            }
                            function onKeysOffered() {
                                tile.takeOfferedKeys();
                            }
                            function onKeysReturned() {
                                tile.returnKeys();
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
    Loader {
        id: overview

        anchors.fill: stage
        active: root.count === 0 || root.pending
        sourceComponent: StageOverview {
            pending: root.pending
        }
    }
}
