pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// What agents point at in the page, and where the other people in it are.
Item {
    id: root

    required property var browser
    required property Models.BrowserVideo feed
    required property string address
    required property bool pictured

    /// The person works in the page now.
    function dismiss(): void {
        pointer.shown = null;
        highlight.dismiss();
    }

    Item {
        id: highlight

        readonly property bool pictured: root.pictured
        readonly property var current: root.browser.highlight || null
        readonly property string highlightKey: current ? JSON.stringify(current) : ""
        property var shown: null
        property var dismissedAt: null
        property rect box: Qt.rect(0, 0, 0, 0)
        property bool animateBox: false
        readonly property string kind: Models.Agents.kindNamed(shown ? shown.agent : "")

        function dismiss(): void {
            if (shown)
                dismissedAt = shown.at;
            shown = null;
        }

        function place(item, glide): bool {
            if (!item)
                return false;
            const topLeft = root.feed.viewPoint(item.x, item.y);
            const bottomRight = root.feed.viewPoint(item.x + item.width, item.y + item.height);
            if (topLeft === undefined || topLeft === null || bottomRight === undefined || bottomRight === null)
                return false;
            animateBox = glide && shown !== null && !KodosiTheme.reduceMotion;
            box = Qt.rect(topLeft.x, topLeft.y, bottomRight.x - topLeft.x, bottomRight.y - topLeft.y);
            return true;
        }

        function update(): void {
            if (!current || current.at === dismissedAt) {
                shown = null;
                return;
            }
            if (!place(current, true))
                return;
            shown = current;
        }

        anchors.fill: parent
        enabled: false
        opacity: shown && root.pictured ? 1 : 0
        visible: opacity > 0
        Accessible.ignored: true
        Component.onCompleted: update()
        onHighlightKeyChanged: update()
        onPicturedChanged: if (pictured) update()
        onWidthChanged: if (shown) place(shown, false)
        onHeightChanged: if (shown) place(shown, false)

        Connections {
            target: root.feed

            function onWindowChanged(): void {
                if (highlight.shown)
                    highlight.place(highlight.shown, false);
                else if (highlight.current)
                    highlight.update();
            }
        }

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
        Behavior on box {
            enabled: highlight.animateBox
            PropertyAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic }
        }
        CanvasPointer {
            targetRect: highlight.box
            pointing: true
            badge: AgentMark {
                kind: highlight.kind
                size: 18
                working: false
            }
        }
    }
    Item {
        id: pointer

        readonly property var doing: root.browser.doing || null
        readonly property string doingKey: doing ? JSON.stringify(doing) : ""
        readonly property bool highlighted: !!root.browser.highlight
        readonly property string page: root.address
        property var shown: null
        property real atX: 0
        property real atY: 0
        readonly property string kind: Models.Agents.kindNamed(shown ? shown.agent : "")

        function place(): void {
            if (!doing || !doing.point || highlighted)
                return;
            const at = root.feed.viewPoint(doing.point.x, doing.point.y);
            if (at === undefined || at === null)
                return;
            glide.enabled = shown !== null;
            atX = at.x;
            atY = at.y;
            shown = doing;
            if (doing.kind === "click")
                arrow.click();
        }

        anchors.fill: parent
        enabled: false
        opacity: shown ? 1 : 0
        visible: opacity > 0
        Accessible.ignored: true
        onDoingKeyChanged: doing ? place() : leave.restart()
        onHighlightedChanged: if (highlighted) shown = null
        onPageChanged: shown = null

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }

        Timer {
            id: leave

            interval: 1000
            onTriggered: {
                if (!root.browser.doing)
                    pointer.shown = null;
            }
        }
        Behavior on atX { id: glide; NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
        Behavior on atY { enabled: glide.enabled; NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
        CanvasPointer {
            id: arrow
            targetRect: Qt.rect(pointer.atX, pointer.atY, 0, 0)
            pressed: !!pointer.shown && root.browser.doing?.kind === "click"
            badge: AgentMark {
                kind: pointer.kind
                size: 18
                working: root.browser.doing !== undefined && root.browser.doing !== null
            }
        }
    }
    Repeater {
        model: root.feed.pointers.length

        CanvasPointer {
            id: person
            required property int index
            readonly property var peer: root.feed.pointers[index]
            readonly property var at: peer && root.feed.width && root.feed.height && root.feed.window.width && root.feed.window.height
                ? root.feed.viewPoint(peer.x, peer.y) : null

            targetRect: Qt.rect(at?.x ?? 0, at?.y ?? 0, 0, 0)
            visible: !!at
            tint: peer ? Identity.personTint(peer.person) : "transparent"
            badge: Rectangle {
                width: Math.min(name.implicitWidth + 10, Math.max(0, person.width - 8))
                height: name.implicitHeight + 2
                radius: height / 2
                color: person.tint
                Caption {
                    id: name
                    anchors.centerIn: parent
                    width: Math.max(0, parent.width - 10)
                    text: person.peer ? person.peer.name : ""
                    color: KodosiTheme.onTint
                }
            }
        }
    }
}
