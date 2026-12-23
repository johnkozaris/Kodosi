pragma ComponentBehavior: Bound
pragma Translator: "SessionTile"

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The first line of a tile: what the session is, how it stands and what someone can do with it.
Rectangle {
    id: root

    required property var session
    required property string sessionId
    required property string sessionName
    required property Look look
    required property var power
    required property bool away
    required property bool unreachable
    property bool active: false
    property bool joined: false
    property bool projectEmbedded: false
    property bool canvasOpen: false
    property bool chatting: false
    property bool zoomed: false
    property bool pointed: false
    property bool renaming: false
    /// What the session could not do last.
    property string problem: ""
    readonly property var viewers: Identity.viewers(session)
    readonly property bool remoteConnected: session.kind === "remote" && session.connectionState === "connected"
    readonly property bool lostComputer: remoteConnected && away && !unreachable
    readonly property string remoteState: !remoteConnected ? "" : unreachable ? qsTr("Offline") : session.trouble || ""
    readonly property string notice: remoteConnected && !away && session.status !== "reconnecting" ? session.message || "" : ""

    signal selected()
    signal facePicked(string face)
    signal keysReturned()
    signal canvasRequested(string section)
    signal shareRequested()
    signal inspectRequested()
    signal findRequested()
    signal closeRequested()

    topLeftRadius: KodosiTheme.radiusTile
    topRightRadius: KodosiTheme.radiusTile
    color: root.joined ? "transparent" : root.active ? root.look.bandSelected : root.look.band

    TapHandler { onTapped: root.selected() }
    SessionDragSource {
        anchors.fill: parent
        enabled: !root.projectEmbedded
        sessionId: root.sessionId
    }
    RowLayout {
        id: headerRow

        anchors.fill: parent
        anchors.leftMargin: root.projectEmbedded ? 11 : 9
        anchors.rightMargin: root.canvasOpen ? 20 : 6
        spacing: 8

        AgentMark {
            visible: !root.projectEmbedded
            program: root.session.program || ""
            size: 20
            session: root.session
        }
        KKey {
            id: nameButton

            Layout.maximumWidth: Math.max(80, root.width * 0.4)
            Layout.leftMargin: -6
            Layout.rightMargin: -6
            implicitHeight: KodosiTheme.scaled(24)
            focusInk: root.look.accentStrong
            visible: !root.projectEmbedded && !root.renaming
            enabled: root.session.isOwner === true
            tip: enabled ? qsTr("Rename") : ""
            leftPadding: 6
            rightPadding: 6
            Accessible.name: root.sessionName
            Accessible.description: enabled ? qsTr("Renames the session") : ""
            onClicked: {
                root.selected();
                root.renaming = true;
            }

            fill: nameButton.hovered && nameButton.enabled ? KodosiTheme.mix(root.look.lifted, root.look.ink, 0.1) : "transparent"
            contentItem: PlainLabel {
                text: root.sessionName
                color: root.look.ink
                font.weight: Font.DemiBold
                verticalAlignment: Text.AlignVCenter
            }
        }
        RenameField {
            Layout.preferredWidth: Math.min(240, Math.max(140, root.width * 0.35))
            implicitHeight: KodosiTheme.scaled(24)
            visible: root.renaming
            compact: true
            name: root.session.name || ""
            look: root.look
            Accessible.name: qsTr("Session name")
            onNamed: name => Models.SessionActions.rename(root.sessionId, name)
            onEnded: {
                const hadKeys = activeFocus;
                root.renaming = false;
                if (hadKeys)
                    root.keysReturned();
            }

            background: Rectangle {
                radius: KodosiTheme.radiusXs
                color: root.look.well
                border.width: 1
                border.color: KodosiTheme.alpha(root.look.accent, 0.75)
            }
        }
        Loader {
            active: !root.projectEmbedded && root.session.canSwitchFace === true
            visible: active
            sourceComponent: faceSwitchComponent
        }
        RowLayout {
            id: location

            readonly property string host: root.projectEmbedded || root.session.kind === "remote" ? root.session.hostLabel || "" : ""
            readonly property string place: root.projectEmbedded ? root.session.folderName || "" : root.session.placeName || ""
            readonly property string placeGlyph: root.projectEmbedded ? "folder"
                : root.session.placeKind === "container" || root.session.placeKind === "vm" ? "container" : "server"

            Layout.fillWidth: false
            Layout.maximumWidth: Math.max(80, root.width * 0.45)
            visible: host.length > 0 || place.length > 0
            spacing: 4
            Accessible.role: Accessible.StaticText
            Accessible.name: host.length > 0 && place.length > 0 ? qsTr("%1 on %2").arg(place, host) : host + place
            ToolTip.text: root.projectEmbedded ? root.session.displayDirectory || host : root.session.placeLabel || host
            ToolTip.visible: locationHover.hovered && ToolTip.text.length > 0
            ToolTip.delay: Tip.delay

            HoverHandler { id: locationHover }
            KIcon {
                size: KodosiTheme.scaled(11)
                visible: location.host.length > 0
                name: Models.Devices.computerIcons[root.session.hostDeviceId || ""] || "machines"
                color: root.look.inkMuted
            }
            Caption {
                visible: location.host.length > 0
                text: location.host
                color: root.look.inkMuted
                font.weight: Font.Medium
            }
            KIcon {
                size: KodosiTheme.scaled(13)
                Layout.leftMargin: -2
                Layout.rightMargin: -2
                visible: location.host.length > 0 && location.place.length > 0
                name: "chevron-right"
                color: root.look.inkFaint
            }
            KIcon {
                size: KodosiTheme.scaled(11)
                visible: location.place.length > 0
                name: location.placeGlyph
                color: KodosiTheme.mix(root.look.ink, root.look.inkMuted, 0.35)
            }
            Caption {
                Layout.fillWidth: true
                visible: location.place.length > 0
                text: location.place
                color: KodosiTheme.mix(root.look.ink, root.look.inkMuted, 0.35)
                font.weight: Font.Medium
                elide: Text.ElideMiddle
            }
        }
        Loader {
            active: root.projectEmbedded && root.session.canSwitchFace === true
            visible: active
            sourceComponent: faceSwitchComponent
        }
        KButton {
            visible: (root.session.added ?? -1) >= 0
            compact: true
            variant: KButton.Ghost
            text: "+" + root.session.added + " \u2212" + root.session.removed
            Accessible.name: qsTr("Lines added: %1. Lines removed: %2.").arg(root.session.added).arg(root.session.removed)
            tip: qsTr("Show the changes")
            onClicked: {
                if (Models.SessionActions.showChanges(root.sessionId))
                    root.canvasRequested("files");
            }
        }
        Item {
            id: activityAndKeys

            readonly property real gap: dosiKeys.visible ? headerRow.spacing : 0

            Layout.fillWidth: true
            Layout.minimumWidth: dosiKeys.visible ? dosiKeys.narrowest : 0
            implicitWidth: activityLine.implicitWidth + gap + (dosiKeys.visible ? dosiKeys.widest : 0)
            implicitHeight: Math.max(activityLine.implicitHeight, dosiKeys.visible ? dosiKeys.implicitHeight : 0)

            ActivityLine {
                id: activityLine

                anchors.verticalCenter: parent.verticalCenter
                width: Math.max(0, activityAndKeys.width - activityAndKeys.gap - (dosiKeys.visible ? dosiKeys.width : 0))
                visible: width >= implicitWidth || width >= KodosiTheme.scaled(28)
                session: root.session
                color: root.look.inkMuted
            }
            DosiKeys {
                id: dosiKeys

                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                sessionId: root.sessionId
                room: activityAndKeys.width
            }
        }
        KButton {
            visible: root.session.offersContinue === true
            compact: true
            text: qsTr("Continue")
            onClicked: Models.SessionActions.continueTask(root.sessionId)
        }
        HelperMarks {
            session: root.session
        }
        StatusSign {
            session: root.session
            look: root.look
            size: 12
        }
        Caption {
            color: root.away || root.unreachable ? root.look.caution : root.look.inkFaint
            text: root.lostComputer && root.power.problem ? root.power.problem
                : root.remoteState || (root.session.status === "closing" ? qsTr("Closing") : "")
            visible: text.length > 0
            Layout.maximumWidth: 420
        }
        KButton {
            compact: true
            enabled: root.power.canWake === true
            terminalLook: root.look
            opacity: root.pointed || root.active && !root.joined ? 1 : 0.6
            text: root.power.busy === "waking" ? qsTr("Waking…") : qsTr("Wake")
            variant: KButton.Ghost
            visible: root.lostComputer && root.power.away === "asleep"

            onClicked: Models.Devices.wake(root.session.hostDeviceId)
        }
        KButton {
            compact: true
            terminalLook: root.look
            opacity: root.pointed || root.active && !root.joined ? 1 : 0.6
            text: qsTr("Try again")
            variant: KButton.Ghost
            visible: root.unreachable && root.remoteConnected

            onClicked: Models.Account.retryConnection()
        }
        Caption {
            Layout.fillWidth: true
            Layout.maximumWidth: Math.ceil(implicitWidth)
            color: root.look.inkFaint
            text: root.notice
            visible: root.notice.length > 0
        }
        AvatarStack {
            visible: root.viewers.length > 0
            userIds: root.viewers
            size: 20
            limit: 3
            look: root.look
            ring: root.look.band
        }
        KIconButton {
            glyph: "warning"
            size: 26
            terminalLook: root.look
            visible: root.problem.length > 0
            glyphColor: root.look.caution
            Accessible.name: qsTr("Session action failed")
            onClicked: operationFailure.open()
        }
        Loader {
            active: !root.canvasOpen
            visible: active
            sourceComponent: Row {
                spacing: 6

                CanvasSwitch {
                    anchors.verticalCenter: parent.verticalCenter
                    session: root.session
                    look: root.look
                    onPicked: section => root.canvasRequested(section)
                }
                KIconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    glyph: "canvas"
                    size: 26
                    terminalLook: root.look
                    Accessible.name: qsTr("Canvas")
                    onClicked: root.canvasRequested("")
                }
                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 1
                    height: 14
                    color: KodosiTheme.alpha(root.look.hairline, 0.8)
                }
                SessionKeys {
                    anchors.verticalCenter: parent.verticalCenter
                    session: root.session
                    sessionId: root.sessionId
                    look: root.look
                    chatting: root.chatting
                    projectEmbedded: root.projectEmbedded
                    zoomed: root.zoomed
                    resting: !root.pointed && !root.active
                    onShareRequested: root.shareRequested()
                    onInspectRequested: root.inspectRequested()
                    onFindRequested: root.findRequested()
                    onCloseRequested: root.closeRequested()
                }
            }
        }
    }
    Component {
        id: faceSwitchComponent

        SegmentedPill {
            compact: true
            symbolic: true
            look: root.look
            options: [{ value: "terminal", label: qsTr("Terminal"), icon: "terminal" },
                { value: "chat", label: qsTr("Chat"), icon: "chat" }]
            currentValue: root.session.shownFace || "terminal"
            onActivated: value => root.facePicked(value)
        }
    }
    KPopover {
        id: operationFailure
        x: Math.max(0, root.width - width - 8)
        y: 40
        transformOrigin: Popup.TopRight
        width: Math.min(360, root.width - 16)
        padding: 16
        contentItem: ColumnLayout {
            spacing: 12
            KReadOnlyText { Layout.fillWidth: true; text: root.problem }
            KButton {
                text: qsTr("Dismiss")
                compact: true
                onClicked: { root.problem = ""; operationFailure.close(); }
            }
        }
    }
}
