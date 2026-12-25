import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// How much of one limit an account used, and when the limit starts again.
Item {
    id: root

    required property var usage
    /// The time that the limit is for. An account without limits has none.
    required property var period
    /// The model that the limit is for, when an agent has one for each.
    required property string scope
    required property bool loading
    required property double now
    readonly property real dial: 26
    readonly property var limit: usage && period
        ? usage.limits.find(entry => scope ? entry.scope === scope && entry.minutes === period.minutes : entry.window === period.window) ?? null : null
    readonly property string reset: limit ? Models.Launcher.resetIn(limit, now) : ""

    implicitHeight: period ? dial + 16 : dial

    UsageDial {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: parent.top
        visible: root.limit !== null || !root.usage
        limit: root.limit
        loading: root.loading
        size: root.dial
    }
    PlainLabel {
        anchors.bottom: parent.bottom
        width: parent.width
        visible: root.reset.length > 0
        horizontalAlignment: Text.AlignHCenter
        text: root.reset
        color: KodosiTheme.inkFaint
        font.pixelSize: KodosiTheme.fontCaption2
        font.weight: Font.Medium
        font.features: { "tnum": 1 }
        fontSizeMode: Text.HorizontalFit
        minimumPixelSize: Math.round(KodosiTheme.fontCaption2 * 0.75)
    }
}
