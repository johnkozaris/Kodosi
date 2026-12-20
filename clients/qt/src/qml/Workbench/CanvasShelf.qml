pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Templates as T
import Kodosi.Models 1.0 as Models

/// Every file of a canvas as a card, in the order the files were shown.
KScrollView {
    id: root

    required property string sessionId
    required property var files

    signal menuRequested(file: var, source: Item, position: point)

    contentWidth: availableWidth
    objectName: "canvas.shelf"
    Accessible.id: objectName

    Flow {
        x: 16
        y: 18
        width: root.availableWidth - 32
        spacing: 14

        Repeater {
            model: root.files

            AbstractButton {
                id: card

                required property var modelData
                readonly property bool fresh: Models.Canvas.revision >= 0 && Models.Canvas.isNew(root.sessionId, modelData.key)

                width: 104
                height: 122
                hoverEnabled: true
                objectName: "canvas.card." + modelData.key
                Accessible.id: objectName
                Accessible.name: modelData.name
                contentItem: Column {
                    spacing: 8

                    Item {
                        id: sheet

                        width: card.width
                        height: 76
                        transform: [
                            Rotation {
                                origin.x: sheet.width / 2
                                origin.y: sheet.height
                                angle: card.hovered ? -1.2 : 0

                                Behavior on angle { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
                            },
                            Translate {
                                y: card.hovered ? -2 : 0

                                Behavior on y { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
                            }
                        ]

                        Raised {
                            anchors.fill: parent
                            radius: KodosiTheme.radiusMd
                            fill: KodosiTheme.lifted
                            elevation: card.hovered ? 2 : 1
                            visible: card.modelData.missing !== true
                        }
                        DashedSlot {
                            anchors.fill: parent
                            radius: KodosiTheme.radiusMd
                            visible: card.modelData.missing === true
                        }
                        IconTile {
                            anchors.centerIn: parent
                            iconName: FileKinds.glyph(card.modelData.kind)
                            tint: card.modelData.missing === true ? KodosiTheme.inkFaint : KodosiTheme.tileAmber
                            size: 28
                        }
                        BreathingDot { x: parent.width - 4; y: -3; size: 7; color: KodosiTheme.glowOrange; visible: card.fresh }
                    }
                    PlainLabel {
                        width: card.width
                        text: card.modelData.name
                        color: card.modelData.missing === true ? KodosiTheme.inkFaint : KodosiTheme.ink
                        font.pixelSize: KodosiTheme.fontFootnote
                        font.weight: Font.Medium
                        horizontalAlignment: Text.AlignHCenter
                        elide: Text.ElideMiddle
                    }
                    PlainLabel {
                        width: card.width
                        text: card.modelData.missing === true ? qsTr("Missing")
                            : FileKinds.name(card.modelData.kind, card.modelData.view) + " · " + FileKinds.size(card.modelData.bytes || 0)
                        color: KodosiTheme.inkFaint
                        font.pixelSize: KodosiTheme.fontCaption
                        horizontalAlignment: Text.AlignHCenter
                        elide: Text.ElideRight
                    }
                }
                background: Item {}
                onClicked: Models.Canvas.pick(root.sessionId, modelData.key)
                T.ContextMenu.onRequested: position => root.menuRequested(card.modelData, card, position)

                RemoveKey {
                    x: -6
                    y: -6
                    z: 2
                    size: 18
                    visible: card.hovered
                    backed: true
                    objectName: "canvas.card.remove." + card.modelData.key
                    onClicked: Models.Canvas.remove(root.sessionId, card.modelData.key)
                }
            }
        }
    }
}
