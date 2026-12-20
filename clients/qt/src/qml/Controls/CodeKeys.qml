pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

/// A code shown as keys, one for each character. In a narrow place the keys shrink to fit.
Row {
    id: root

    property string code: ""
    /// The width the row may take. Zero means as much as it wants.
    property real room: 0
    readonly property var characters: code.split("")
    readonly property int gaps: characters.filter(character => character === "-" || character === " ").length
    readonly property real fit: room > 0 && characters.length > gaps
        ? Math.min(1, (room - gaps * 12 - (characters.length - 1) * spacing) / ((characters.length - gaps) * KodosiTheme.scaled(40)))
        : 1

    spacing: 6
    Accessible.role: Accessible.StaticText

    Repeater {
        model: root.characters

        Item {
            id: key

            required property string modelData
            readonly property bool separator: modelData === "-" || modelData === " "

            width: separator ? 12 : Math.floor(KodosiTheme.scaled(40) * root.fit)
            height: Math.floor(KodosiTheme.scaled(52) * root.fit)

            Raised { anchors.fill: parent; visible: !key.separator; radius: KodosiTheme.radiusMd * root.fit }
            Text {
                anchors.centerIn: parent
                text: key.modelData
                color: key.separator ? KodosiTheme.inkFaint : KodosiTheme.ink
                font.family: "monospace"
                font.pixelSize: Math.round(KodosiTheme.scaled(24) * root.fit)
                font.weight: Font.DemiBold
            }
        }
    }
}
