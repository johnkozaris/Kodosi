pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Where the session of a tile runs: its computer, and its folder or the machine that it reached from there.
RowLayout {
    id: root

    required property var session
    required property bool projectEmbedded
    required property Look look
    readonly property string host: projectEmbedded || session.kind === "remote" ? session.hostLabel || "" : ""
    readonly property string place: projectEmbedded ? session.folderName || "" : session.placeName || ""
    readonly property string placeGlyph: projectEmbedded ? "folder"
        : session.placeKind === "container" || session.placeKind === "vm" ? "container" : "server"

    spacing: 4
    Accessible.role: Accessible.StaticText
    Accessible.name: host.length > 0 && place.length > 0 ? qsTr("%1 on %2").arg(place, host) : host + place
    ToolTip.text: projectEmbedded ? session.displayDirectory || host : session.placeLabel || host
    ToolTip.visible: hover.hovered && ToolTip.text.length > 0
    ToolTip.delay: Tip.delay

    HoverHandler { id: hover }
    KIcon {
        size: KodosiTheme.scaled(11)
        visible: root.host.length > 0
        name: Models.Devices.computerIcons[root.session.hostDeviceId || ""] || "machines"
        color: root.look.inkMuted
    }
    Caption {
        visible: root.host.length > 0
        text: root.host
        color: root.look.inkMuted
        font.weight: Font.Medium
    }
    KIcon {
        size: KodosiTheme.scaled(13)
        Layout.leftMargin: -2
        Layout.rightMargin: -2
        visible: root.host.length > 0 && root.place.length > 0
        name: "chevron-right"
        color: root.look.inkFaint
    }
    KIcon {
        size: KodosiTheme.scaled(11)
        visible: root.place.length > 0
        name: root.placeGlyph
        color: KodosiTheme.mix(root.look.ink, root.look.inkMuted, 0.35)
    }
    Caption {
        Layout.fillWidth: true
        visible: root.place.length > 0
        text: root.place
        color: KodosiTheme.mix(root.look.ink, root.look.inkMuted, 0.35)
        font.weight: Font.Medium
        elide: Text.ElideMiddle
    }
}
