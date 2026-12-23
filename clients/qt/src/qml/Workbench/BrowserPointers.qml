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
    readonly property var doing: browser.doing || null
    readonly property var highlight: browser.highlight || null
    /// When the highlight came that the person no longer looks at.
    property var dismissedAt: null

    /// The person works in the page now.
    function dismiss(): void {
        dismissedAt = highlight?.at ?? null;
        hand.step = null;
    }
    function inView(part: rect): rect {
        if (!feed.width || !feed.height || !feed.window.width || !feed.window.height)
            return Qt.rect(0, 0, 0, 0);
        const from = feed.viewPoint(part.x, part.y);
        const to = feed.viewPoint(part.x + part.width, part.y + part.height);
        return Qt.rect(from.x, from.y, to.x - from.x, to.y - from.y);
    }

    visible: feed.window.width > 0 && feed.window.height > 0
    enabled: false
    Accessible.ignored: true
    onHighlightChanged: if (highlight) hand.step = null
    onAddressChanged: hand.step = null

    /// An agent's pointer. It glides over the page to its next target, but moves at once when the page does.
    component AgentPointer: CanvasPointer {
        id: pointer

        /// What the agent points at, or null. The pointer fades where it was.
        property var step: null
        property bool working: false
        property string agent: ""
        property rect part: Qt.rect(0, 0, 0, 0)

        targetRect: root.inView(part)
        opacity: step && root.pictured ? 1 : 0
        visible: opacity > 0
        badge: AgentMark {
            kind: Models.Agents.kindNamed(pointer.agent)
            size: 18
            working: pointer.working
        }
        onStepChanged: {
            if (!step)
                return;
            agent = step.agent;
            const at = step.point ?? step;
            part = Qt.rect(at.x, at.y, at.width ?? 0, at.height ?? 0);
        }

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
        Behavior on part {
            enabled: pointer.visible
            PropertyAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic }
        }
    }

    AgentPointer {
        step: root.highlight && root.highlight.at !== root.dismissedAt ? root.highlight : null
        pointing: true
    }
    AgentPointer {
        id: hand

        readonly property string now: root.doing ? JSON.stringify(root.doing) : ""

        pressed: root.doing?.kind === "click"
        working: !!root.doing
        onNowChanged: {
            if (!root.doing?.point || root.highlight)
                return;
            step = root.doing;
            if (root.doing.kind === "click")
                click();
        }
    }
    Timer {
        interval: 1000
        running: !root.doing
        onTriggered: hand.step = null
    }
    Repeater {
        model: root.feed.pointers.length

        CanvasPointer {
            id: person

            required property int index
            readonly property var peer: root.feed.pointers[index] ?? null

            targetRect: root.inView(Qt.rect(peer?.x ?? 0, peer?.y ?? 0, 0, 0))
            visible: !!peer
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
