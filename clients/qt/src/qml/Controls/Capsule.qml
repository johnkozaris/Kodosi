import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// A few words that stand above other things for a while.
Raised {
    default property alias contents: row.data
    property bool shown: true

    implicitWidth: row.implicitWidth + 24
    implicitHeight: Math.max(KodosiTheme.scaled(34), row.implicitHeight + 12)
    radius: height / 2
    fill: look.lifted
    elevation: 2
    opacity: shown ? 1 : 0
    visible: opacity > 0
    Accessible.role: Accessible.StaticText

    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }

    RowLayout {
        id: row

        anchors.centerIn: parent
        width: Math.max(0, parent.width - 24)
        spacing: 8
    }
}
