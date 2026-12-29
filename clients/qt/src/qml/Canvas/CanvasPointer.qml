pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.impl
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property rect targetRect
    property var session: null
    property string name: session?.name || ""
    property bool pressed: false
    property bool verified: false
    property string note: ""
    property color tint: agent && !session.dosi ? Identity.accountTint(kind, session.programAccount ?? -1) : KodosiTheme.lightLook.accent
    readonly property bool agent: !!session
    readonly property string kind: Models.Agents.kind(session?.program || "")
    readonly property var metrics: agent ? {
        scale: 1, beside: Qt.point(15.5, 21), below: Qt.point(11, 30.5),
        line: 22, start: 12.5, end: 10, font: 12, arrowShadow: Qt.point(1.9, 3.7), nameShadow: Qt.point(1.2, 2.4)
    } : {
        scale: 0.66, beside: Qt.point(10.5, 14.5), below: Qt.point(7, 20),
        line: 19, start: 11, end: 9, font: 11, arrowShadow: Qt.point(1.2, 2.4), nameShadow: Qt.point(1, 2)
    }
    readonly property real x0: Math.max(0, targetRect.x)
    readonly property real y0: Math.max(0, targetRect.y)
    readonly property real x1: Math.min(width, targetRect.x + targetRect.width)
    readonly property real y1: Math.min(height, targetRect.y + targetRect.height)
    readonly property bool framed: x1 > x0 && y1 > y0
    readonly property bool exact: !framed || (!KodosiTheme.reduceMotion && (pressed || contact.running))
    readonly property point across: axis(x0, x1, Math.min(16, (x1 - x0) * 0.25), 28 * metrics.scale, width)
    readonly property point down: axis(y0, y1, Math.min(12, (y1 - y0) * 0.3), 47 * metrics.scale, height)
    readonly property real dx: across.y
    readonly property real dy: down.y
    property real pressure: contact.running ? 1 : 0
    property real reach: exact ? 0 : 1
    readonly property real tipX: (x0 + x1) / 2 * (1 - reach) + across.x * reach
    readonly property real tipY: (y0 + y1) / 2 * (1 - reach) + down.x * reach

    anchors.fill: parent
    enabled: false
    Accessible.ignored: true

    // The tip and direction on one axis. Turn the arrow over if the control is too close to the edge.
    function axis(near: real, far: real, inset: real, room: real, extent: real): point {
        const at = Math.min(far - inset, extent - room);
        return at < near + inset && near + inset >= room ? Qt.point(near + inset, -1) : Qt.point(Math.max(at, 0), 1);
    }
    function click(): void {
        if (!KodosiTheme.reduceMotion)
            contact.restart();
    }

    Timer { id: contact; interval: 160 }
    Behavior on pressure { NumberAnimation { duration: Math.min(KodosiTheme.motionHover, 80); easing.type: Easing.OutCubic } }
    Behavior on reach { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

    Item {
        anchors.fill: parent
        visible: root.x1 >= root.x0 && root.y1 >= root.y0

        // Keep the drawing surface local to the pointer. Moving a person's cursor only translates it.
        Canvas {
            id: art

            readonly property real frameLeft: root.framed ? Math.max(2, root.x0 - 5.25) : root.tipX
            readonly property real frameTop: root.framed ? Math.max(2, root.y0 - 5.25) : root.tipY
            readonly property real frameRight: root.framed ? Math.min(root.width - 2, root.x1 + 5.25) : root.tipX
            readonly property real frameBottom: root.framed ? Math.min(root.height - 2, root.y1 + 5.25) : root.tipY
            readonly property rect box: Qt.rect(frameLeft - x, frameTop - y, frameRight - frameLeft, frameBottom - frameTop)
            readonly property rect tag: Qt.rect(label.x - x, label.y - y, label.width, label.height)
            readonly property point tip: Qt.point(root.tipX - x, root.tipY - y)
            readonly property color black: KodosiTheme.darkLook.shadow
            readonly property color white: KodosiTheme.onTint
            readonly property color fill: root.tint
            readonly property real sx: root.dx * root.metrics.scale
            readonly property real sy: root.dy * root.metrics.scale
            readonly property real push: root.pressure
            readonly property bool eyes: root.session?.dosi === true

            x: Math.min(frameLeft, label.visible ? label.x : frameLeft, root.tipX + Math.min(0, 27 * sx)) - 4
            y: Math.min(frameTop, label.visible ? label.y : frameTop, root.tipY + Math.min(0, 32 * sy)) - 4
            width: Math.ceil(Math.max(frameRight, label.visible ? label.x + label.width : frameRight, root.tipX + Math.max(0, 27 * sx)) - x) + 6
            height: Math.ceil(Math.max(frameBottom, label.visible ? label.y + label.height : frameBottom, root.tipY + Math.max(0, 32 * sy)) - y) + 6
            antialiasing: true

            onBoxChanged: requestPaint()
            onTagChanged: requestPaint()
            onTipChanged: requestPaint()
            onFillChanged: requestPaint()
            onSxChanged: requestPaint()
            onSyChanged: requestPaint()
            onPushChanged: requestPaint()
            onEyesChanged: requestPaint()

            onPaint: {
                const ctx = getContext("2d");
                ctx.reset();
                const shadow = KodosiTheme.alpha(black, 0.38);
                const hand = (x, y) => {
                    const a = tip.x + x, b = tip.y + y;
                    ctx.moveTo(a + 1.1 * sx, b + 16.55 * sy);
                    ctx.arcTo(a - 1.9 * sx, b - 3 * sy, a + 31.3 * sx, b + 18.4 * sy, 2.5 * root.metrics.scale);
                    ctx.arcTo(a + 31.3 * sx, b + 18.4 * sy, a + 15 * sx, b + 22.9 * sy, 5 * root.metrics.scale);
                    ctx.arcTo(a + 15 * sx, b + 22.9 * sy, a + 4.1 * sx, b + 36.1 * sy, 5.75 * root.metrics.scale);
                    ctx.arcTo(a + 4.1 * sx, b + 36.1 * sy, a - 1.9 * sx, b - 3 * sy, 5 * root.metrics.scale);
                    ctx.closePath();
                };
                const capsule = (x, y) => {
                    const r = Math.min(11, tag.height / 2);
                    ctx.roundedRect(tag.x + x, tag.y + y, tag.width, tag.height, r, r);
                };
                const solid = (shape, x, y) => {
                    ctx.save();
                    ctx.beginPath();
                    shape(x, y);
                    ctx.fillStyle = fill;
                    ctx.fill();
                    ctx.clip();
                    ctx.fillRule = Qt.OddEvenFill;
                    for (const step of [1, -1]) {
                        ctx.beginPath();
                        ctx.rect(0, 0, width, height);
                        shape(x + step, y + step);
                        ctx.fillStyle = step > 0 ? KodosiTheme.alpha(white, 0.24) : KodosiTheme.alpha(black, 0.2);
                        ctx.fill();
                    }
                    ctx.restore();
                };
                if (root.framed) {
                    const radius = Math.min(20, 0.36 * Math.min(box.width, box.height));
                    ctx.lineWidth = 2.5;
                    ctx.strokeStyle = shadow;
                    ctx.beginPath();
                    ctx.roundedRect(box.x + 0.8, box.y + 1.6, box.width, box.height, radius, radius);
                    ctx.stroke();
                    const h = push * 0.0075;
                    ctx.strokeStyle = fill;
                    ctx.beginPath();
                    ctx.roundedRect(box.x + h * box.width, box.y + h * box.height, box.width * (1 - 2 * h), box.height * (1 - 2 * h), radius, radius);
                    ctx.stroke();
                    ctx.save();
                    ctx.globalCompositeOperation = "destination-out";
                    ctx.lineWidth = 4;
                    ctx.beginPath();
                    hand(push * 0.8, push * 1.7);
                    ctx.stroke();
                    ctx.restore();
                }
                ctx.beginPath();
                hand(root.metrics.arrowShadow.x, root.metrics.arrowShadow.y);
                ctx.fillStyle = shadow;
                ctx.fill();
                if (label.visible) {
                    ctx.beginPath();
                    capsule(root.metrics.nameShadow.x, root.metrics.nameShadow.y);
                    ctx.fill();
                    solid(capsule, 0, 0);
                    ctx.save();
                    ctx.beginPath();
                    capsule(0, 0);
                    ctx.clip();
                    ctx.beginPath();
                    hand(1.5, 2.9);
                    ctx.fillStyle = KodosiTheme.alpha(black, 0.32);
                    ctx.fill();
                    ctx.restore();
                }
                solid(hand, push * 0.8, push * 1.7);
                if (eyes) {
                    const x = tip.x + root.dx * 9.7 + push * 0.8;
                    const y = tip.y + root.dy * 14.9 + push * 1.7;
                    ctx.fillStyle = white;
                    ctx.beginPath();
                    ctx.ellipse(x - 4.55, y - 2.9, 3.7, 5.8);
                    ctx.ellipse(x + 0.85, y - 2.9, 3.7, 5.8);
                    ctx.fill();
                }
            }
        }
        Item {
            id: label

            readonly property real start: root.metrics.start
            readonly property real line: root.metrics.line
            readonly property real beside: root.tipX + root.dx * root.metrics.beside.x - (root.dx < 0 ? width : 0)
            readonly property bool beyond: beside < 4 || beside + width > root.width - 4
            readonly property real alternate: root.tipX + root.dx * root.metrics.below.x - (root.dx > 0 ? width : 0)
            readonly property real drop: beyond ? root.metrics.below.y : root.metrics.beside.y

            visible: root.name.length > 0
            x: beyond ? Math.max(4, Math.min(alternate, root.width - width - 4)) : beside
            y: Math.max(4, Math.min(root.tipY + root.dy * drop - (root.dy < 0 ? height : 0), root.height - height - 4))
            width: start + Math.max(title.width + (check.visible ? 14 : 0), detail.width) + root.metrics.end
            height: line + (detail.visible ? detail.height + 3 : 0)

            Text {
                id: title
                x: label.start
                width: Math.min(implicitWidth, 160, Math.max(0, root.width - 32))
                height: label.line
                verticalAlignment: Text.AlignVCenter
                text: root.name
                textFormat: Text.PlainText
                elide: Text.ElideRight
                font.family: KodosiTheme.fontFamily
                font.pixelSize: KodosiTheme.scaled(root.metrics.font)
                font.weight: Font.DemiBold
                color: KodosiTheme.onTint
            }
            KIcon {
                id: check
                visible: root.verified
                x: title.x + title.width + 4
                y: (label.line - height) / 2
                name: "check"
                size: 10
                color: KodosiTheme.onTint
            }
            Text {
                id: detail
                x: label.start
                y: label.line
                visible: text.length > 0
                width: Math.min(implicitWidth, 160, Math.max(0, root.width - 32))
                text: root.note
                textFormat: Text.PlainText
                maximumLineCount: 3
                elide: Text.ElideRight
                wrapMode: Text.Wrap
                lineHeight: KodosiTheme.scaled(15)
                lineHeightMode: Text.FixedHeight
                font.family: KodosiTheme.fontFamily
                font.pixelSize: KodosiTheme.fontCaption
                color: KodosiTheme.onTint
            }
        }
        Item {
            visible: root.agent
            x: root.tipX + root.dx * 9.7 + 0.8 * root.pressure
            y: root.tipY + root.dy * 14.9 + 1.7 * root.pressure
            IconImage {
                anchors.centerIn: parent
                width: 12.5
                height: width
                sourceSize.width: 32
                color: KodosiTheme.onTint
                source: !root.agent || root.session.dosi || root.kind === "shell" ? ""
                    : "qrc:/qt/qml/Kodosi/qml/assets/providers/" + root.kind + (root.kind === "claude" ? "-mark.svg" : "-dark.svg")
            }
            KIcon {
                anchors.centerIn: parent
                visible: root.agent && !root.session.dosi && root.kind === "shell"
                name: "prompt"
                size: 12
                color: KodosiTheme.onTint
            }
        }
    }
}
