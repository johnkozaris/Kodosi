pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property string sessionId
    required property string computer
    required property bool shared
    required property bool offline
    property var controlled: null
    property var session: null
    property point mouseAt: Qt.point(0, 0)
    property bool panStopped: false
    property bool followingAgent: false
    readonly property bool live: video.showing === "live"
    readonly property bool pictured: live || video.showing === "resting"
    readonly property bool controls: video.access.input !== false && (!controlled || !!controlled.inputGeneration)
    readonly property real panBand: 36
    readonly property real fastestPan: 900

    function displayName(index: int): string {
        return index <= 0 ? qsTr("Main display") : qsTr("Display %1").arg(index + 1);
    }
    function sourceName(): string {
        const source = video.source;
        if (source.kind === "window") {
            const window = video.windows.find(each => each.id === source.id);
            return window ? window.title || window.app : qsTr("Window");
        }
        if (source.kind === "display")
            return displayName(video.displays.findIndex(each => each.id === source.id));
        return qsTr("Screen");
    }
    function edgePan(along: real, length: real): real {
        const speed = depth => fastestPan * Math.min(Math.max(depth / panBand, 0), 1);
        return speed(panBand - (length - along)) - speed(panBand - along);
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 36
            Layout.leftMargin: 6
            Layout.rightMargin: 6
            spacing: 4

            KButton {
                visible: !root.controlled
                Layout.maximumWidth: 280
                variant: KButton.Ghost
                compact: true
                iconName: video.source.kind === "window" ? "window" : "display"
                text: root.sourceName()
                Accessible.name: root.sourceName()
                Accessible.description: qsTr("Show another display or window")
                onClicked: sources.toggle()

                KeyPopup {
                    id: sources
                    sourceComponent: KMenu {
                        id: sourceList

                        MenuItems {
                            menu: sourceList
                            model: video.displays

                            KMenuItem {
                                required property var modelData
                                required property int index

                                text: root.displayName(index)
                                iconName: "display"
                                onTriggered: video.show("display", modelData.id)
                            }
                        }
                        MenuItems {
                            menu: sourceList
                            after: video.displays.length
                            model: video.windows

                            KMenuItem {
                                required property var modelData

                                text: modelData.title ? modelData.title + " – " + modelData.app : modelData.app
                                iconName: "window"
                                onTriggered: video.show("window", modelData.id)
                            }
                        }
                    }
                }
            }
            KIconButton {
                visible: video.zoomed && root.pictured
                glyph: "shrink"
                size: 26
                Accessible.name: qsTr("Show the whole screen")
                onClicked: {
                    root.followingAgent = false;
                    video.showWhole();
                }
            }
            KButton {
                visible: root.controlled?.phase === "agent"
                enabled: root.live
                text: qsTr("Follow agent")
                compact: true
                variant: root.followingAgent ? KButton.Tinted : KButton.Secondary
                onClicked: {
                    root.followingAgent = !root.followingAgent;
                    if (root.followingAgent)
                        video.followMark();
                    else
                        video.showWhole();
                }
            }
            Item { Layout.fillWidth: true }
        }
        Footnote {
            Layout.leftMargin: 12
            Layout.rightMargin: 12
            Layout.bottomMargin: 6
            visible: !root.controlled && !root.controls && root.pictured
            text: qsTr("%1 does not allow control. Allow it in Kodosi's settings there.").arg(root.computer)
            color: KodosiTheme.caution
            font.weight: Font.Medium
            wraps: true
        }
        Rectangle {
            id: surface

            Layout.fillWidth: true
            Layout.fillHeight: true
            color: root.pictured ? KodosiTheme.darkLook.terminal : KodosiTheme.sheet
            clip: true
            activeFocusOnTab: true
            Accessible.role: Accessible.Graphic
            Accessible.name: root.sourceName()

            Behavior on color { ColorAnimation { duration: KodosiTheme.motionFade } }

            onActiveFocusChanged: {
                if (!activeFocus)
                    video.letGo();
            }
            Keys.onPressed: event => {
                if (!root.live || !root.controls)
                    return;
                if (event.matches(StandardKey.Paste)) {
                    event.accepted = true;
                    video.paste();
                    return;
                }
                event.accepted = video.key(event.key, event.text, event.modifiers, true);
            }
            Keys.onReleased: event => {
                event.accepted = event.matches(StandardKey.Paste) || video.key(event.key, event.text, event.modifiers, false);
            }

            MouseArea {
                id: area

                anchors.fill: parent
                enabled: root.live
                acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
                hoverEnabled: true
                cursorShape: manual.visible ? Qt.BlankCursor : Qt.ArrowCursor

                onPressed: mouse => {
                    surface.forceActiveFocus();
                    video.pointer("press", mouse.x, mouse.y, mouse.button, mouse.modifiers);
                    if (manual.visible)
                        manual.click();
                }
                onReleased: mouse => video.pointer("release", mouse.x, mouse.y, mouse.button, mouse.modifiers)
                onCanceled: video.letGo()
                onPositionChanged: mouse => {
                    root.mouseAt = Qt.point(mouse.x, mouse.y);
                    root.panStopped = false;
                    video.pointer("move", mouse.x, mouse.y, mouse.buttons, mouse.modifiers);
                }
                onWheel: wheel => {
                    if (wheel.modifiers & Qt.ControlModifier) {
                        root.followingAgent = false;
                        const steps = (wheel.angleDelta.y !== 0 ? wheel.angleDelta.y : wheel.pixelDelta.y) / 120;
                        video.zoom(Math.pow(1.25, steps), wheel.x, wheel.y);
                        return;
                    }
                    video.wheel(wheel.x, wheel.y, wheel.pixelDelta, wheel.angleDelta, wheel.phase, wheel.modifiers);
                }
            }
            Models.ScreenVideo {
                id: video

                onCopied: notice.show(true)
                onPasteTooLarge: notice.show(false)

                windowOnly: !!root.controlled
                onWindowMarkChanged: if (root.followingAgent) followMark()
                authorized: root.controlled?.inputGeneration || 0
                anchors.fill: parent
                documents: Models.CanvasDocuments
                canvas: Models.Canvas
                sessionId: root.sessionId
                shared: root.shared
                offline: root.offline
                active: root.visible && KodosiTheme.shown
                rest: root.live ? 0 : 1
                opacity: root.pictured ? 1 : 0
                visible: opacity > 0

                Behavior on rest { NumberAnimation { duration: KodosiTheme.motionFade } }
                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
            }
            PinchHandler {
                target: null
                enabled: root.live
                onScaleChanged: delta => {
                    root.followingAgent = false;
                    video.zoom(delta, centroid.position.x, centroid.position.y);
                }
            }
            DragHandler {
                target: null
                enabled: root.live
                minimumPointCount: 2
                onTranslationChanged: delta => {
                    root.followingAgent = false;
                    video.pan(-delta.x, -delta.y);
                }
            }
            FrameAnimation {
                readonly property real dx: root.edgePan(root.mouseAt.x, surface.width)
                readonly property real dy: root.edgePan(root.mouseAt.y, surface.height)

                running: root.live && video.zoomed && !video.follows && (area.containsMouse || area.pressed) && !root.panStopped
                    && surface.width > root.panBand * 3 && surface.height > root.panBand * 3 && (dx !== 0 || dy !== 0)
                onTriggered: {
                    if (!video.pan(dx * frameTime, dy * frameTime)) {
                        root.panStopped = true;
                        return;
                    }
                    video.pointer("move", root.mouseAt.x, root.mouseAt.y, area.pressedButtons, 0);
                }
            }
            Image {
                readonly property var at: video.computerPointer

                x: at.x ?? 0
                y: at.y ?? 0
                width: at.width ?? 0
                height: at.height ?? 0
                source: at.image ?? ""
                visible: root.pictured && !!at.image && !(area.containsMouse && root.controls)
                    && (!root.controlled || root.controlled.phase === "human")
                smooth: true
                Accessible.ignored: true
            }
            CanvasPointer {
                id: manual
                visible: root.controlled?.phase === "human" && root.live && root.controls && area.containsMouse
                targetRect: Qt.rect(area.mouseX, area.mouseY, 0, 0)
                pressed: area.pressed
            }
            CanvasPointer {
                id: marker
                readonly property bool directed: root.controlled?.phase === "live"
                readonly property var box: (root.controlled?.phase === "agent" || directed) && video.windowMark.step !== undefined
                    ? video.windowMark : null
                readonly property rect frame: video.windowFrame
                readonly property int step: box?.step ?? -1
                targetRect: Qt.rect(frame.x + frame.width * (box?.x || 0) / 10000,
                    frame.y + frame.height * (box?.y || 0) / 10000,
                    frame.width * (box?.width || 0) / 10000, frame.height * (box?.height || 0) / 10000)
                pointing: box?.action === "point"
                reveal: box?.action === "click" || box?.action === "set"
                verified: box?.verified === true
                visible: !!box && root.live && (pointing || dwell.running)
                onStepChanged: {
                    if (!box)
                        return;
                    dwell.restart();
                    if (reveal)
                        click();
                }
                Timer { id: dwell; interval: 1600 }
                badge: Rectangle {
                    readonly property bool caption: !!marker.box?.note || marker.verified
                    visible: !marker.directed
                    width: contents.implicitWidth + (caption ? 11 : 6)
                    height: contents.implicitHeight + 6
                    color: caption ? KodosiTheme.lifted : "transparent"
                    border.color: KodosiTheme.hairline
                    border.width: caption ? 1 : 0
                    radius: KodosiTheme.radiusSm
                    RowLayout {
                        id: contents
                        x: 3
                        y: 3
                        spacing: 5
                        AgentMark {
                            visible: !root.session?.dosi
                            program: root.session?.program || ""
                            session: root.session
                            size: 18
                        }
                        DosiFace {
                            visible: !!root.session?.dosi
                            size: 18
                            mood: "resting"
                            still: true
                        }
                        Footnote {
                            visible: !!marker.box?.note
                            Layout.maximumWidth: Math.max(0, Math.min(172, surface.width - 70))
                            text: marker.box?.note || ""
                            color: KodosiTheme.ink
                            wrapMode: Text.Wrap
                            maximumLineCount: 3
                        }
                        KIcon {
                            visible: marker.verified && !marker.box?.note
                            size: 12
                            name: "check"
                            color: KodosiTheme.ready
                        }
                    }
                }
            }
            VideoCover {
                anchors.fill: parent
                showing: video.showing
                computer: root.computer
                failure: qsTr("Can't show the screen")
                problem: video.problem
                onRetried: video.retry()
            }
            ClipboardNote {
                id: notice
            }
        }
    }
}
