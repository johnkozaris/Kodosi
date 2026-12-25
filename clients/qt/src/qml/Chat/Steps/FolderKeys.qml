pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

/// One key for all files, and one for each folder that has some of them.
Well {
    id: root

    signal picked(folder: string)

    required property var folders
    required property string scope

    implicitWidth: keys.implicitWidth + 6
    implicitHeight: keys.implicitHeight + 6
    radius: height / 2

    Flickable {
        anchors.fill: parent
        anchors.margins: 3
        contentWidth: keys.implicitWidth
        contentHeight: keys.implicitHeight
        flickableDirection: Flickable.HorizontalFlick
        boundsBehavior: Flickable.StopAtBounds
        clip: true

        Row {
            id: keys

            spacing: 2

            Repeater {
                model: root.folders

                KKey {
                    id: place

                    required property var modelData
                    readonly property bool active: root.scope === modelData.dir

                    horizontalPadding: 8
                    implicitHeight: KodosiTheme.scaled(22)
                    radius: height / 2
                    focusInk: root.look.accentStrong
                    text: modelData.words
                    onClicked: root.picked(modelData.dir)
                    background: Raised {
                        visible: place.active
                        radius: height / 2
                        look: root.look
                        fill: root.look.raised
                    }
                    contentItem: Caption {
                        verticalAlignment: Text.AlignVCenter
                        text: place.text
                        color: place.active ? root.look.ink : root.look.inkFaint
                    }
                }
            }
        }
    }
}
