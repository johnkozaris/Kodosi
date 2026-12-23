pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

KKey {
    id: root

    implicitWidth: 40
    implicitHeight: 40
    give: 0.95
    tip: Models.Dosi.status.line
    underlined: true
    Accessible.name: "Dosi"
    Accessible.description: Models.Dosi.status.line

    onClicked: Models.Dosi.status.state === "unavailable" ? Models.DesktopState.showSettings(Models.DesktopState.Dosi) : Models.DesktopState.openDosi()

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
                visible: face.questions > 0
                size: 9
                session: ({ sign: "question", signLabel: qsTr("Dosi has a question") })
            }
            NewDot {
                x: parent.width - width / 2 + 1
                y: -height / 2 - 1
                visible: face.news
            }
        }
    }
}
