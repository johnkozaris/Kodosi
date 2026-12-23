pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

/// The look of the one tip that all views share. While a tip shows, or just did, the next one comes at once.
Item {
    id: root

    Component.onCompleted: {
        const tip = ToolTip.toolTip;
        tip.padding = 7;
        const surface = background.createObject(root) as Raised;
        const label = content.createObject(root) as PlainLabel;
        surface.parent = null;
        label.parent = null;
        label.text = Qt.binding(() => tip.text);
        tip.background = surface;
        tip.contentItem = label;
        tip.enter = enter.createObject(root);
        tip.exit = null;
    }

    Connections {
        function onOpened() {
            cool.stop();
            Tip.warm = true;
        }
        function onClosed() {
            cool.restart();
        }

        target: root.ToolTip.toolTip
    }
    Timer {
        id: cool
        interval: 600
        onTriggered: Tip.warm = false
    }
    Component {
        id: background
        Raised { radius: KodosiTheme.radiusSm; fill: KodosiTheme.lifted; elevation: 2 }
    }
    Component {
        id: content
        PlainLabel { font.pixelSize: KodosiTheme.fontCaption; font.weight: Font.Medium }
    }
    Component {
        id: enter
        Transition {
            NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Tip.warm ? 0 : KodosiTheme.motionHover; easing.type: Easing.BezierSpline; easing.bezierCurve: KodosiTheme.outCurve }
            NumberAnimation { property: "scale"; from: 0.96; to: 1; duration: Tip.warm ? 0 : KodosiTheme.motionHover; easing.type: Easing.BezierSpline; easing.bezierCurve: KodosiTheme.outCurve }
        }
    }
}
