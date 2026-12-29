pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// What agents point at in the page, and where the other people in it are.
Item {
    id: root

    required property var browser
    required property var session
    required property Models.BrowserVideo feed
    required property bool pictured
    readonly property var doing: browser.doing || null
    readonly property var highlight: browser.highlight || null
    /// When the highlight came that the person no longer looks at.
    property var dismissedAt: null

    /// The person works in the page now.
    function dismiss(): void {
        dismissedAt = highlight?.at ?? null;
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

    CanvasPointer {
        id: hand

        readonly property var step: root.highlight && root.highlight.at !== root.dismissedAt ? root.highlight : null
        readonly property var stamp: step?.at
        property rect part: Qt.rect(0, 0, 0, 0)

        session: root.session
        pressed: root.doing === "click"
        targetRect: root.inView(part)
        opacity: step && root.pictured ? 1 : 0
        visible: opacity > 0
        onStampChanged: if (step && root.doing === "click") click()
        onStepChanged: {
            if (!step)
                return;
            part = Qt.rect(step.x, step.y, step.width, step.height);
        }

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
        Behavior on part {
            enabled: hand.visible
            PropertyAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic }
        }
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
            name: peer?.name || ""
        }
    }
}
