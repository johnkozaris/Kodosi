pragma ComponentBehavior: Bound
pragma Translator: "ChatDock"

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

/// The pictures and files in the box of an unsent message.
Flickable {
    id: root

    required property Models.Attachments attachments
    required property string identifier
    property Look look: KodosiTheme.look
    /// The colour behind the row. It rounds the corners of the pictures.
    property color ground: look.lifted

    function reveal(entry: Item): void {
        const bottom = entry.y + Math.min(entry.height, height)
        if (entry.y < contentY)
            contentY = entry.y
        else if (bottom > contentY + height)
            contentY = bottom - height
    }

    implicitHeight: Math.min(contentHeight, 112)
    contentWidth: width
    contentHeight: entries.implicitHeight
    interactive: contentHeight > height
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    ScrollBar.vertical: KScrollBar {}

    component Entry: Item {
        id: entry

        required property int index
        required property string kind
        default property alias content: frame.data
        property real span: 48
        property bool removes: true

        signal removed

        width: frame.width + 4
        height: 52
        objectName: root.identifier + "." + kind + "." + index

        Rectangle {
            id: frame

            y: 4
            width: entry.span
            height: 48
            radius: KodosiTheme.radiusMd
            color: root.look.raised
        }
        Rectangle {
            anchors.fill: frame
            radius: frame.radius
            color: "transparent"
            border.width: 1
            border.color: KodosiTheme.alpha(root.look.hairline, 0.8)
        }
        KKey {
            id: remove

            x: frame.width - width + 4
            visible: entry.removes
            enabled: !root.attachments.sending
            width: 20
            height: 20
            tip: Accessible.name
            radius: width / 2
            focusGap: 2
            focusInk: root.look.accentStrong
            focusPolicy: Qt.TabFocus
            objectName: root.identifier + "." + entry.kind + ".remove." + entry.index
            Accessible.name: qsTr("Remove")
            onActiveFocusChanged: if (activeFocus) root.reveal(entry)
            onClicked: entry.removed()

            background: Raised {
                radius: height / 2
                look: root.look
                fill: remove.hovered ? KodosiTheme.mix(root.look.lifted, root.look.ink, 0.1) : root.look.lifted
            }
            contentItem: Item {
                KIcon {
                    anchors.centerIn: parent
                    size: 10
                    name: "close"
                    color: remove.hovered ? root.look.ink : root.look.inkMuted
                }
            }
        }
    }

    Flow {
        id: entries

        width: root.width
        spacing: 8

        Repeater {
            model: root.attachments.pictures

            Entry {
                id: picture

                required property var modelData

                kind: "picture"
                Accessible.role: Accessible.Graphic
                Accessible.name: qsTr("Picture")
                onRemoved: root.attachments.removePicture(index)

                KIcon {
                    x: 14
                    y: 14
                    visible: thumbnail.status !== Image.Ready
                    size: 20
                    name: "picture"
                    color: root.look.inkMuted
                }
                Image {
                    id: thumbnail

                    width: 48
                    height: 48
                    source: picture.modelData.thumbnail
                    fillMode: Image.PreserveAspectCrop
                    smooth: true
                }
                Rectangle {
                    x: -5
                    y: -5
                    width: 58
                    height: 58
                    radius: KodosiTheme.radiusMd + 5
                    color: "transparent"
                    border.width: 5
                    border.color: root.ground
                }
            }
        }
        Repeater {
            model: root.attachments.preparing

            Entry {
                kind: "picture.preparing"
                removes: false
                Accessible.role: Accessible.Graphic
                Accessible.name: qsTr("Picture")

                Spinner {
                    x: 17
                    y: 17
                    size: 14
                }
            }
        }
        Repeater {
            model: root.attachments.files

            Entry {
                id: file

                required property var modelData

                kind: "file"
                span: face.implicitWidth
                Accessible.role: Accessible.StaticText
                Accessible.name: file.modelData.name
                onRemoved: root.attachments.removeFile(index)

                Row {
                    id: face

                    height: 48
                    leftPadding: 12
                    rightPadding: 16
                    spacing: 8

                    KIcon {
                        id: mark

                        anchors.verticalCenter: parent.verticalCenter
                        size: KodosiTheme.scaled(18)
                        name: "doc"
                        color: root.look.inkMuted
                    }
                    PlainLabel {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.max(0, Math.min(implicitWidth, KodosiTheme.scaled(180), root.width - 40 - mark.width))
                        text: file.modelData.name
                        color: root.look.ink
                        font.pixelSize: KodosiTheme.fontFootnote
                        elide: Text.ElideMiddle
                        Accessible.ignored: true
                    }
                }
            }
        }
    }
}
