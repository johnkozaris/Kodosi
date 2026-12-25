import Kodosi 1.0
import QtQuick

/// A plan of an agent, on a card.
Item {
    id: root

    required property Look look
    property alias rows: prose.rows
    property alias blocks: prose.blocks
    property alias live: prose.live

    signal linkActivated(string link)

    implicitHeight: prose.implicitHeight + 24

    Raised {
        anchors.fill: parent
        radius: KodosiTheme.radiusLg
        look: root.look
        fill: root.look.raised
    }
    AgentProse {
        id: prose

        x: 12
        y: 12
        width: parent.width - 24
        look: root.look
        onLinkActivated: link => root.linkActivated(link)
    }
}
