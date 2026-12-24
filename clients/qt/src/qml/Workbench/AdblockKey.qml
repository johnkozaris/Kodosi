pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

/// Shows what the browser blocks on this page, and switches it.
KKey {
    id: root

    /// What the browser says about its ad blocker, or nothing yet.
    required property var blocker
    required property string address
    required property int blockedCount
    readonly property bool on: !blocker || blocker.enabled !== false
    readonly property bool paused: on && !!blocker && blocker.paused === true
    readonly property string host: hostOf(address)
    readonly property string status: !on ? qsTr("Off everywhere")
        : paused ? qsTr("Paused on this site")
        : blockedCount > 0 ? qsTr("%n blocked", "", blockedCount)
        : qsTr("Nothing blocked")
    readonly property bool blocking: on && !paused
    /// The switch counts for the site that shows, and not for all.
    readonly property bool siteMode: on && host.length > 0
    readonly property string badgeText: blocking && root.blockedCount > 0
        ? (root.blockedCount > 99 ? "99+" : String(root.blockedCount)) : ""
    readonly property bool showBadge: badgeText.length > 0
    readonly property bool open: popover.opened
    readonly property bool lit: hovered && enabled
    readonly property color keyBg: open ? KodosiTheme.raised
        : lit ? KodosiTheme.look.buttonFace(true)
        : KodosiTheme.sheet

    signal switched(bool wanted, bool site)

    function hostOf(address: string): string {
        if (!address)
            return "";
        try {
            const parsed = new URL(address);
            if (parsed.protocol !== "http:" && parsed.protocol !== "https:")
                return "";
            return parsed.hostname.replace(/\.+$/, "").toLowerCase();
        } catch (error) {
            return "";
        }
    }

    radius: Math.min(KodosiTheme.radiusMd, 26 * 0.32)
    give: 0.95
    tip: !open ? qsTr("Ad blocking") : ""
    implicitWidth: showBadge ? (root.blockedCount > 99 ? 36 : 33) : 26
    implicitHeight: 26
    Accessible.name: qsTr("Ad blocking")
    Accessible.description: root.status
    onClicked: popover.toggle()

    Behavior on implicitWidth { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

    contentItem: Item {
        KIcon {
            anchors.centerIn: parent
            anchors.horizontalCenterOffset: root.showBadge ? -(root.implicitWidth - 26) * 0.40 : 0
            anchors.verticalCenterOffset: root.showBadge ? -0.5 : 0
            size: 15
            name: root.blocking ? "shield" : "shield-off"
            solid: root.open
            color: !root.enabled ? KodosiTheme.mix(KodosiTheme.inkFaint, KodosiTheme.sheet, 0.35)
                : root.paused ? KodosiTheme.caution
                : !root.on ? (root.lit || root.open ? KodosiTheme.inkMuted : KodosiTheme.inkFaint)
                : root.open ? KodosiTheme.accentStrong
                : root.lit ? KodosiTheme.ink
                : KodosiTheme.inkMuted
        }
        Rectangle {
            visible: root.showBadge
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.rightMargin: 1.2
            anchors.bottomMargin: 0.7
            width: badgeBox.width + 2.6
            height: badgeBox.height + 2.6
            radius: 4.3
            color: root.keyBg
        }
        Rectangle {
            id: badgeBox

            visible: root.showBadge
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.rightMargin: 2.5
            anchors.bottomMargin: 2
            width: Math.max(11, badgeLabel.implicitWidth + 6)
            height: 11
            radius: 3
            color: root.open ? KodosiTheme.accent : KodosiTheme.lifted
            border.width: root.open ? 0 : 0.5
            border.color: KodosiTheme.hairline

            PlainLabel {
                id: badgeLabel

                anchors.centerIn: parent
                text: root.badgeText
                color: root.open ? KodosiTheme.accentInk : KodosiTheme.ink
                font.pixelSize: 9
                font.weight: Font.Bold
            }
        }
    }
    background: Item {
        Fade {
            anchors.fill: parent
            shown: root.open
            duration: KodosiTheme.motionSnappy
            sourceComponent: Raised { radius: root.radius }
        }
        Fade {
            anchors.fill: parent
            shown: root.lit && !root.open
            sourceComponent: Bezel {
                radius: root.radius
                quiet: true
                pressed: root.pressed
                fill: KodosiTheme.look.buttonFace(true)
            }
        }
    }

    KeyPopup {
        id: popover
        trailing: true
        gap: 6
        sourceComponent: KPopover {
            width: 264
            padding: 14

            contentItem: ColumnLayout {
                spacing: 12

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 10

                    Rectangle {
                        Layout.preferredWidth: 28
                        Layout.preferredHeight: 28
                        radius: KodosiTheme.radiusSm
                        color: !root.on ? KodosiTheme.well
                            : root.paused ? KodosiTheme.cautionSoft
                            : KodosiTheme.readySoft

                        KIcon {
                            anchors.centerIn: parent
                            size: 14
                            name: root.blocking ? "shield" : "shield-off"
                            solid: root.on
                            color: !root.on ? KodosiTheme.inkFaint
                                : root.paused ? KodosiTheme.caution
                                : KodosiTheme.ready
                        }
                    }
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 1

                        Footnote {
                            Layout.fillWidth: true
                            text: root.on && root.host.length > 0 ? root.host : qsTr("Ad blocking")
                            color: KodosiTheme.ink
                            font.weight: Font.DemiBold
                            elide: Text.ElideMiddle
                        }
                        Caption {
                            Layout.fillWidth: true
                            text: root.status
                            color: root.paused ? KodosiTheme.caution : KodosiTheme.inkMuted
                        }
                    }
                }
                Item {
                    Layout.fillWidth: true
                    implicitHeight: toggleRow.implicitHeight + 16

                    Raised {
                        anchors.fill: parent
                        radius: KodosiTheme.radiusMd
                        fill: KodosiTheme.raised
                    }
                    RowLayout {
                        id: toggleRow

                        anchors.fill: parent
                        anchors.leftMargin: 10
                        anchors.rightMargin: 10
                        spacing: 8

                        Footnote {
                            Layout.fillWidth: true
                            text: root.siteMode ? qsTr("Block on this site") : qsTr("Block ads and trackers")
                            color: KodosiTheme.ink
                            font.weight: Font.Medium
                        }
                        KSwitch {
                            on: root.siteMode ? !root.paused : root.on
                            Accessible.name: root.siteMode ? qsTr("Block on this site") : qsTr("Block ads and trackers")
                            onSwitched: wanted => root.switched(wanted, root.siteMode)
                        }
                    }
                }
                Rectangle {
                    Layout.fillWidth: true
                    visible: root.host.length > 0
                    implicitHeight: 1
                    color: KodosiTheme.hairline
                    opacity: 0.6
                }
                RowLayout {
                    Layout.fillWidth: true
                    visible: root.host.length > 0
                    spacing: 8

                    KKey {
                        id: offEverywhere

                        visible: root.on
                        Accessible.name: qsTr("Turn off everywhere")
                        onClicked: root.switched(false, false)

                        contentItem: Caption {
                            text: qsTr("Turn off everywhere")
                            color: offEverywhere.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                            font.weight: Font.Medium
                        }
                        background: null
                    }
                    Item { Layout.fillWidth: true }
                    Caption {
                        text: qsTr("Reloads page")
                    }
                }
            }
        }
    }
}
