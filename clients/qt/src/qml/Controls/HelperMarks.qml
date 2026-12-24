pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

/// How many helpers an agent has at work.
Item {
    id: root

    property var session: null
    readonly property int count: session ? session.helpers ?? 0 : 0
    readonly property bool working: count > 0
    readonly property color tint: Identity.accountTint(Models.Agents.kind(session ? session.program || "" : ""),
        session && session.programAccount !== undefined ? session.programAccount : -1)
    property bool ready: false
    property bool instant: false

    implicitWidth: marks.implicitWidth
    implicitHeight: marks.implicitHeight
    visible: working
    Accessible.role: Accessible.StaticText
    Accessible.name: qsTr("%n helpers work", "", count)
    Accessible.ignored: !visible

    Component.onCompleted: ready = true

    Loader {
        id: marks

        active: root.working
        sourceComponent: Row {
            id: row

            spacing: 2
            ToolTip.visible: hover.hovered
            ToolTip.text: root.Accessible.name
            ToolTip.delay: Tip.delay
            Component.onCompleted: {
                if (root.ready && !root.instant && !KodosiTheme.reduceMotion)
                    arrive.start()
            }

            HoverHandler { id: hover }
            Repeater {
                model: Math.min(root.count, 3)

                Rectangle {
                    width: 6
                    height: 6
                    radius: 2
                    color: root.tint
                }
            }
            NumberAnimation { id: arrive; target: row; property: "scale"; from: 0.6; to: 1; duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot }
        }
    }
}
