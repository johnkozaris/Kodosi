import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

MenuSeparator {
    height: visible ? implicitHeight : 0
    contentItem: Rectangle {
        implicitHeight: 1
        color: KodosiTheme.hairline
    }
}
