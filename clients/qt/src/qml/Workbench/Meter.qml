pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

Item {
    id: root

    property string title: ""
    property string autoWords: ""
    property var options: []
    property string current: ""
    property bool bars: false
    readonly property bool anyCostsMore: options.some(entry => entry.costsMore === true)
    readonly property bool shownCostsMore: !!track.shown?.detail

    signal picked(string id)

    implicitWidth: 290
    implicitHeight: anyCostsMore ? note.y + note.implicitHeight + 12 : 76
    Accessible.role: Accessible.Grouping
    Accessible.name: title

    TextMetrics {
        id: autoMetrics
        text: qsTr("Auto")
        font.family: KodosiTheme.fontFamily
        font.pixelSize: KodosiTheme.fontCaption
        font.weight: Font.DemiBold
    }
    PlainLabel {
        x: 14
        y: 10
        text: root.title
        color: KodosiTheme.inkFaint
        font.pixelSize: KodosiTheme.fontCaption
        font.weight: Font.Medium
    }
    PlainLabel {
        anchors.right: parent.right
        anchors.rightMargin: 14
        y: 9
        text: track.shown?.id ? track.shown.label : root.autoWords
        color: KodosiTheme.inkMuted
        font.pixelSize: KodosiTheme.fontFootnote
        font.weight: Font.Medium
    }
    ChoiceStrip {
        id: track

        x: 14
        y: 34
        width: root.width - 28
        identifier: root.objectName
        current: root.current
        autoWidth: Math.ceil(autoMetrics.advanceWidth) + 20
        bars: root.bars
        options: [{ id: "", label: autoMetrics.text }].concat(root.options.map(option => ({
            id: option.id, label: option.label, detail: option.costsMore ? note.text : ""
        })))
        onPicked: id => root.picked(id)
    }
    PlainLabel {
        id: note

        x: 14
        y: track.y + track.height + 8
        width: root.width - 28
        visible: root.anyCostsMore
        opacity: root.shownCostsMore ? 1 : 0
        text: qsTr("Costs more with this model.")
        color: KodosiTheme.inkMuted
        font.pixelSize: KodosiTheme.fontFootnote
        wrapMode: Text.WordWrap
        Accessible.ignored: !root.shownCostsMore

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionHover } }
    }
}
