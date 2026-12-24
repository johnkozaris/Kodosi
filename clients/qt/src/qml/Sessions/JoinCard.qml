pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// Says who joined a session, while that is news.
Item {
    id: root

    required property Look look
    /// Who came last while this device looked on, and when.
    required property var joined
    readonly property string user: joined?.userId ?? ""
    readonly property real since: joined?.at ?? 0
    readonly property int stay: 3200

    onSinceChanged: {
        appearance.stop()
        opacity = 0
        if (Date.now() - since < stay)
            appearance.start()
    }

    implicitWidth: card.implicitWidth
    implicitHeight: 44
    opacity: 0

    Loader {
        id: card

        anchors.fill: parent
        active: root.opacity > 0
        sourceComponent: Raised {
            implicitWidth: row.implicitWidth + 24
            radius: KodosiTheme.radiusLg
            look: root.look
            fill: root.look.lifted
            elevation: 2

            RowLayout {
                id: row
                anchors.verticalCenter: parent.verticalCenter
                x: 9
                spacing: 9

                PersonAvatar { name: Identity.personName(root.user); key: root.user; size: 26 }
                ColumnLayout {
                    spacing: 1
                    PlainLabel { text: qsTr("%1 joined").arg(Identity.personName(root.user)); color: root.look.ink; font.weight: Font.DemiBold }
                    Caption { text: qsTr("Full control"); color: root.look.inkMuted }
                }
            }
        }
    }
    SequentialAnimation {
        id: appearance
        NumberAnimation { target: root; property: "opacity"; to: 1; duration: KodosiTheme.motionFade }
        PauseAnimation { duration: root.stay }
        NumberAnimation { target: root; property: "opacity"; to: 0; duration: KodosiTheme.reduceMotion ? 0 : 500 }
    }
}
