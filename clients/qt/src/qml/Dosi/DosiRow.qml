pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    implicitHeight: head.y + head.height

    Rectangle {
        x: 8
        width: parent.width - 16
        height: 1
        color: KodosiTheme.mix(KodosiTheme.hairline, KodosiTheme.ground, 0.4)
    }
    AbstractButton {
        id: head

        y: 7
        width: parent.width
        height: 32
        hoverEnabled: true
        activeFocusOnTab: true
        scale: pressed ? 0.98 : 1
        objectName: "sidebar.dosi"
        Accessible.id: objectName
        Accessible.name: "Dosi"
        Accessible.description: Models.Dosi.line
        onClicked: Models.Dosi.state === "unavailable" ? Models.DesktopState.showSettings(Models.DesktopState.Dosi) : Models.DesktopState.openDosi()

        Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

        background: Rectangle {
            radius: KodosiTheme.radiusMd
            color: KodosiTheme.alpha(KodosiTheme.ink, head.hovered || head.visualFocus ? 0.06 : 0)
            opacity: boxSpot.hidden ? 0 : 1

            Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }

            FoldSpot {
                id: boxSpot
                anchors.fill: parent
                key: "box"
                place: "row"
                fill: KodosiTheme.ground
                radius: KodosiTheme.radiusMd
            }
        }
        contentItem: RowLayout {
            spacing: 9

            DosiSidebarFace {
                id: face
                Layout.leftMargin: 7
                place: "row"
            }
            RowLayout {
                Layout.fillWidth: true
                Layout.rightMargin: 10
                spacing: 9
                opacity: arrive.progress
                transform: Arrive { id: arrive; delay: 100; rise: 0 }
                onVisibleChanged: {
                    if (visible)
                        arrive.play()
                }

                RollingText {
                    Layout.fillWidth: true
                    text: Models.Dosi.line
                    color: face.asking || face.unseen || head.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                    font.family: "monospace"
                    font.pixelSize: KodosiTheme.fontFootnote
                    elide: Text.ElideRight

                    Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }
                }
                Row {
                    spacing: -3

                    Repeater {
                        model: Models.Dosi.touched

                        Item {
                            id: mark

                            required property var modelData
                            readonly property var session: modelData.kind === "terminal" ? Models.Sessions.presentationForSession(modelData.id) : null

                            width: 16
                            height: 16
                            Component.onCompleted: pop.start()

                            AgentMark {
                                anchors.fill: parent
                                visible: mark.modelData.kind === "terminal"
                                size: 16
                                program: mark.session ? mark.session.program || "" : ""
                                session: mark.session
                                working: false
                            }
                            ProjectSigil {
                                anchors.fill: parent
                                visible: mark.modelData.kind === "project"
                                key: mark.modelData.id
                                size: 16
                            }
                            ParallelAnimation {
                                id: pop
                                NumberAnimation { target: mark; property: "scale"; from: 0.6; to: 1; duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot }
                                NumberAnimation { target: mark; property: "opacity"; from: 0; to: 1; duration: KodosiTheme.motionFade }
                            }
                        }
                    }
                }
                StatusSign {
                    visible: face.asking
                    session: ({ sign: "question", asks: true, signLabel: qsTr("Dosi has a question") })
                }
                NewDot {
                    visible: !face.asking && face.unseen
                }
            }
        }

        KFocusIndicator { active: head.visualFocus }
    }
}
