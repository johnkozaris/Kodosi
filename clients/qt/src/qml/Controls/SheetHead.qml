pragma Translator: "HistoryView"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// The first line of a sheet with a list: its title, what is about the whole list, and the key that closes it.
RowLayout {
    id: root

    required property string title
    default property alias keys: between.data

    signal closeRequested()

    Layout.fillWidth: true
    Layout.preferredHeight: 60
    Layout.leftMargin: 22
    Layout.rightMargin: 14
    spacing: 10

    PlainLabel {
        Layout.fillWidth: true
        font.pixelSize: KodosiTheme.fontTitle
        font.weight: Font.DemiBold
        text: root.title
    }
    RowLayout {
        id: between

        visible: children.length > 0
        spacing: 10
    }
    KIconButton {
        glyph: "close"
        Accessible.name: qsTr("Close")
        onClicked: root.closeRequested()
    }
}
