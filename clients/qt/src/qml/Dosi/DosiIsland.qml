pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

AbstractButton {
    id: root

    implicitWidth: 40
    implicitHeight: 40
    hoverEnabled: true
    activeFocusOnTab: true
    objectName: "sidebar.dosi"
    Accessible.id: objectName
    Accessible.name: "Dosi"
    Accessible.description: Models.Dosi.line
    ToolTip.visible: hovered
    ToolTip.text: Models.Dosi.line
    ToolTip.delay: Tip.delay
    scale: pressed ? 0.95 : 1

    onClicked: Models.Dosi.state === "unavailable" ? Models.DesktopState.showSettings(Models.DesktopState.Dosi) : Models.DesktopState.openDosi()

    Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

    background: Rectangle {
        radius: KodosiTheme.radiusLg
        color: KodosiTheme.alpha(KodosiTheme.ink, root.hovered || root.visualFocus ? 0.06 : 0)
        opacity: boxSpot.hidden ? 0 : 1

        FoldSpot {
            id: boxSpot
            anchors.fill: parent
            key: "box"
            place: "rail"
            fill: KodosiTheme.ground
            radius: KodosiTheme.radiusLg
        }
    }
    contentItem: Item {
        DosiSidebarFace {
            id: face
            anchors.centerIn: parent
            place: "rail"

            StatusSign {
                x: parent.width - width / 2 + 2
                y: -height / 2 - 2
                visible: face.asking
                size: 9
                session: ({ sign: "question", asks: true, signLabel: qsTr("Dosi has a question") })
            }
            NewDot {
                x: parent.width - width / 2 + 1
                y: -height / 2 - 1
                visible: !face.asking && face.unseen
            }
        }
    }

    KFocusIndicator { active: root.visualFocus }
}
