pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

Item {
    id: root

    property string title
    property var options: []
    property string current: ""

    signal picked(string id)

    implicitWidth: 300
    implicitHeight: detail.y + detail.implicitHeight + 12
    Accessible.role: Accessible.Grouping
    Accessible.name: title

    Caption {
        x: 14
        y: 10
        text: root.title
        font.weight: Font.Medium
    }
    ChoiceStrip {
        id: track

        x: 14
        y: 32
        width: root.width - 28
        current: root.current
        options: root.options
        onPicked: id => root.picked(id)
    }
    Footnote {
        id: detail

        x: 14
        y: track.y + track.height + 8
        width: root.width - 28
        text: track.shown ? track.shown.detail : ""
        wraps: true
    }
}
