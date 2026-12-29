import QtQuick
import Kodosi.Models 1.0 as Models

/// Letters in the middle of a circle, by what one sees of them.
Text {
    id: root

    required property real circle
    readonly property real capitals: 0.7
    readonly property real inkWidth: ink.tightBoundingRect.width * inkScale
    readonly property real inkScale: font.pixelSize / ink.font.pixelSize

    anchors.centerIn: parent
    anchors.alignWhenCentered: false
    anchors.horizontalCenterOffset: (width - inkWidth) / 2 - ink.tightBoundingRect.x * inkScale
    anchors.verticalCenterOffset: (height + capitals * font.pixelSize) / 2 - baselineOffset
    textFormat: Text.PlainText
    font.family: Models.Appearance.initialsFamily
    font.weight: Font.DemiBold
    font.pixelSize: Math.round(circle * Math.min(0.31 / capitals, 0.7 * ink.font.pixelSize / ink.tightBoundingRect.width))

    TextMetrics {
        id: ink

        font.family: root.font.family
        font.weight: root.font.weight
        font.pixelSize: 100
        text: root.text
    }
}
