pragma Translator: "ChatWork"

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts

/// The line above the steps of an agent. It says in short what was done, and opens the steps.
KKey {
    id: root

    required property string words
    required property bool open
    property Component sign: null
    property int failed: 0
    property string duration: ""
    property color ink: look.inkFaint
    property Look look: KodosiTheme.look

    horizontalPadding: 4
    implicitHeight: Math.max(KodosiTheme.scaled(26), implicitContentHeight + 4)
    focusInk: look.accentStrong
    tip: open ? qsTr("Hide the steps") : qsTr("Show the steps")
    Accessible.checkable: true
    Accessible.checked: open
    Accessible.name: [words, failed > 0 ? qsTr("%n failed", "", failed) : "", duration].filter(Boolean).join(", ")
    Accessible.description: tip
    background: Rectangle {
        radius: KodosiTheme.radiusXs
        color: root.hovered ? root.look.raised : "transparent"
    }
    contentItem: RowLayout {
        spacing: 6

        FoldTriangle {
            open: root.open
            color: root.look.inkFaint
        }
        Loader {
            visible: root.sign !== null
            sourceComponent: root.sign
        }
        PlainLabel {
            Layout.fillWidth: true
            Layout.maximumWidth: Math.ceil(implicitWidth)
            text: root.words
            color: root.ink
            font.pixelSize: KodosiTheme.fontFootnote
            elide: Text.ElideRight
        }
        Rectangle {
            visible: root.failed > 0
            implicitWidth: 6
            implicitHeight: 6
            radius: 3
            color: root.look.caution
        }
        PlainLabel {
            visible: root.failed > 0
            text: qsTr("%n failed", "", root.failed)
            color: root.look.caution
            font.pixelSize: KodosiTheme.fontFootnote
        }
        PlainLabel {
            visible: root.duration.length > 0
            text: root.duration
            color: root.look.inkFaint
            font.pixelSize: KodosiTheme.fontFootnote
        }
    }
}
