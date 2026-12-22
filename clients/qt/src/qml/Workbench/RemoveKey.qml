import Kodosi 1.0
import QtQuick

KKey {
    id: root

    property real size: 16
    property bool backed: false

    width: size
    height: size
    give: 0.88
    tip: Accessible.name
    radius: width / 2
    Accessible.name: qsTr("Remove from canvas")

    contentItem: KIcon {
        name: "close"
        color: root.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
    }
    background: Rectangle {
        radius: width / 2
        color: root.backed ? Qt.tint(KodosiTheme.sheet, KodosiTheme.alpha(KodosiTheme.ink, root.hovered ? 0.14 : 0.08))
            : KodosiTheme.alpha(KodosiTheme.ink, root.hovered ? 0.14 : 0.08)
    }
    padding: size * 0.25
}
