pragma ComponentBehavior: Bound
pragma Translator: "SessionTile"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// Says who joined a session.
Item {
    id: root

    required property Look look
    property string user: ""

    function welcome(joined: string): void {
        user = joined
        appearance.restart()
    }

    width: row.implicitWidth + 24
    height: 44
    opacity: 0
    visible: opacity > 0

    Raised {
        anchors.fill: parent
        radius: KodosiTheme.radiusLg
        look: root.look
        fill: root.look.lifted
        elevation: 2
    }
    RowLayout {
        id: row
        anchors.verticalCenter: parent.verticalCenter
        x: 9
        spacing: 9

        PersonAvatar { name: Identity.personName(root.user); key: root.user; size: 26 }
        ColumnLayout {
            spacing: 1
            PlainLabel { text: qsTr("%1 joined").arg(Identity.personName(root.user)); color: root.look.ink; font.weight: Font.DemiBold }
            PlainLabel { text: qsTr("Full control"); color: root.look.inkMuted; font.pixelSize: KodosiTheme.fontCaption }
        }
    }
    SequentialAnimation {
        id: appearance
        NumberAnimation { target: root; property: "opacity"; to: 1; duration: KodosiTheme.motionFade }
        PauseAnimation { duration: 3200 }
        NumberAnimation { target: root; property: "opacity"; to: 0; duration: KodosiTheme.reduceMotion ? 0 : 500 }
    }
}
