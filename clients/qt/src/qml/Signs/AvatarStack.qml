pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

Row {
    id: root

    property var userIds: []
    property real size: 24
    property int limit: 4
    property Look look: KodosiTheme.look
    property color ring: look.surface
    // One more face takes the room of its number.
    readonly property int shown: userIds.length === limit + 1 ? userIds.length : limit
    readonly property int more: Math.max(0, userIds.length - shown)
    /// The widest letters that the next circle must not cover.
    readonly property real widest: {
        let width = 0
        for (let index = more > 0 ? faces.count - 1 : faces.count - 2; index >= 0; --index)
            width = Math.max(width, (faces.itemAt(index) as PersonAvatar)?.inkWidth ?? 0)
        return width
    }

    spacing: -Math.max(0, Math.min(size * 0.28, (size - widest) / 2 - 2))

    Repeater {
        id: faces

        model: root.userIds.slice(0, root.shown)

        PersonAvatar {
            required property string modelData

            name: Identity.personName(modelData)
            key: modelData
            size: root.size
            isSelf: modelData === Models.Account.userId
            ring: root.ring
        }
    }
    Item {
        visible: root.more > 0
        width: root.size
        height: root.size

        Rectangle {
            anchors.fill: parent
            anchors.margins: -2
            radius: width / 2
            color: root.look.well
            border.width: 2
            border.color: root.ring
        }
        Initials {
            circle: root.size
            text: "+" + root.more
            color: root.look.inkMuted
        }
    }
}
