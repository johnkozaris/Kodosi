import Kodosi 1.0
import QtQuick

/// A few words on a small raised pill.
Raised {
    id: root

    property alias text: words.text

    implicitWidth: words.implicitWidth + 18
    implicitHeight: KodosiTheme.scaled(20)
    radius: height / 2

    Caption {
        id: words

        anchors.centerIn: parent
        color: root.look.inkMuted
        font.weight: Font.Medium
    }
}
