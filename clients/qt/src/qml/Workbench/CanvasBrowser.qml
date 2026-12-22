pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Templates as T
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property string sessionId
    required property var browser
    required property string computer
    required property bool offline
    property string askTitle: ""
    property real pressedAt: 0
    property point pressedPoint: Qt.point(0, 0)
    property int clicks: 0
    readonly property string browserState: browser.state || ""
    readonly property string failure: browser.problem || ""
    readonly property string showing: video.showing === "offline" ? "offline"
        : failure.length > 0 ? "failed"
        : browser.getting !== undefined ? "getting"
        : video.showing
    readonly property bool live: showing === "live"
    readonly property bool pictured: live || showing === "resting"
    // A click while the picture was late did nothing. What is typed after it was meant for another field.
    property bool missedClick: false
    readonly property bool canNavigate: browserState === "awake" && !offline && pictured
    readonly property bool blank: !!activeTab && activeTab.loading !== true
        && (activeTab.address.length === 0 || activeTab.address === "about:blank")
    readonly property bool wakes: visible && browserState === "asleep" && failure.length === 0 && !offline && KodosiTheme.shown
    readonly property var parts: video.window
    readonly property var tabs: (parts.tabs || []).length > 0 ? parts.tabs
        : (browser.tabs || []).map(tab => ({ id: tab.id, title: tab.title, address: tab.url, active: tab.active, loading: false, blocked: 0 }))
    readonly property var activeTab: tabs.find(tab => tab.active) || null
    readonly property string activeTabId: activeTab ? activeTab.id : ""
    property bool openingTab: false
    // An address that someone entered while the browser was still starting.
    property string waitingAddress: ""
    // A question that a press above the page brings up takes the keyboard, so the next key cannot go to a chat.
    property real steeredAt: 0
    property Item typedIn: null
    readonly property string shownAddress: activeTab && activeTab.address !== "about:blank" ? activeTab.address : ""
    readonly property int blockedCount: activeTab && activeTab.blocked ? Number(activeTab.blocked) : 0
    readonly property bool adblockEnabled: parts.adblock ? parts.adblock.enabled !== false : true
    readonly property bool adblockPaused: adblockEnabled && !!parts.adblock && parts.adblock.paused === true
    readonly property string pageHost: hostOf(shownAddress)
    readonly property string adblockStatus: !adblockEnabled ? qsTr("Off everywhere")
        : adblockPaused ? qsTr("Paused on this site")
        : blockedCount > 0 ? qsTr("%n blocked", "", blockedCount)
        : qsTr("Nothing blocked")
    readonly property string fileRequest: parts.chooser?.id ?? ""
    property string picking: ""

    signal asking(string words)

    function pickFiles(): void {
        if (!fileRequest || picking === fileRequest || Models.DesktopFiles.busy || !visible)
            return;
        picking = fileRequest;
        if (!Models.DesktopFiles.requestPageFiles(sessionId, fileRequest, parts.chooser.several === true))
            video.step({ kind: "files", chooser: fileRequest, paths: [] });
    }
    onLiveChanged: {
        if (live)
            missedClick = false;
    }
    onCanNavigateChanged: {
        if (!canNavigate) {
            openingTab = false;
            return;
        }
        if (waitingAddress.length > 0)
            video.step({ kind: "open", address: waitingAddress });
        waitingAddress = "";
    }
    onActiveTabIdChanged: {
        const blankTab = activeTab && (!activeTab.address || activeTab.address === "about:blank");
        // The words were meant for the other tab, and never for its page.
        if (address && address.activeFocus && !(openingTab && blankTab))
            address.focus = false;
        openingTab = false;
    }
    onFileRequestChanged: {
        picking = "";
        pickFiles();
    }
    onVisibleChanged: {
        if (!visible)
            video.mute();
        pickFiles();
    }
    onOfflineChanged: {
        if (offline)
            video.mute();
    }
    Connections {
        target: Models.DesktopFiles

        function onBusyChanged() {
            if (!Models.DesktopFiles.busy)
                Qt.callLater(root.pickFiles);
        }
        function onPageFilesPicked(sessionId: string, chooser: string, files: list<url>) {
            if (sessionId === root.sessionId && chooser === root.fileRequest && chooser === root.picking)
                Models.Canvas.giveFiles(sessionId, chooser, files);
        }
    }
    onWakesChanged: {
        if (wakes)
            Models.Canvas.wakeAsleep(sessionId);
    }
    Component.onCompleted: {
        if (wakes)
            Models.Canvas.wakeAsleep(sessionId);
        if (Models.Canvas.opensBrowser(sessionId))
            Qt.callLater(nameNewTab);
    }

    Connections {
        target: Models.Canvas

        function onFilesGiven(sessionId: string, chooser: string, keys: list<string>) {
            if (sessionId === root.sessionId && chooser === root.fileRequest)
                video.step({ kind: "files", chooser: chooser, paths: keys });
        }
    }

    function open(): void {
        const typed = address.text.trim();
        if (typed.length === 0)
            return;
        if (canNavigate)
            video.step({ kind: "open", address: typed });
        else
            waitingAddress = typed;
        surface.forceActiveFocus();
    }
    function newTab(): void {
        if (!canNavigate)
            return;
        video.step({ kind: "newTab" });
        nameNewTab();
    }
    function nameNewTab(): void {
        openingTab = true;
        address.text = "";
        address.forceActiveFocus();
    }
    function steer(step: var): void {
        steeredAt = Date.now();
        video.step(step);
    }
    function closeTab(id: string): void {
        steer({ kind: "closeTab", id: id });
    }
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
    function tabTitle(tab: var): string {
        if (tab.address.length === 0 || tab.address === "about:blank")
            return qsTr("New tab");
        if (tab.title.length > 0 && tab.title !== tab.address)
            return tab.title;
        try {
            return new URL(tab.address).hostname || tab.address;
        } catch (error) {
            return tab.address;
        }
    }
    function cursor(shape: string): int {
        switch (shape) {
        case "pointer": return Qt.PointingHandCursor;
        case "text": return Qt.IBeamCursor;
        case "crosshair": return Qt.CrossCursor;
        case "grab": return Qt.OpenHandCursor;
        case "grabbing": return Qt.ClosedHandCursor;
        case "not-allowed": return Qt.ForbiddenCursor;
        case "wait": return Qt.WaitCursor;
        case "col-resize":
        case "ew-resize": return Qt.SizeHorCursor;
        case "row-resize":
        case "ns-resize": return Qt.SizeVerCursor;
        default: return Qt.ArrowCursor;
        }
    }
    function press(mouse: MouseEvent): void {
        const now = Date.now();
        const near = Math.abs(mouse.x - pressedPoint.x) < 5 && Math.abs(mouse.y - pressedPoint.y) < 5;
        clicks = now - pressedAt < 450 && near ? Math.min(3, clicks + 1) : 1;
        pressedAt = now;
        pressedPoint = Qt.point(mouse.x, mouse.y);
        video.pointer("press", mouse.x, mouse.y, mouse.button, clicks, mouse.modifiers);
    }

    // A press with the mouse leaves the keyboard where it is.
    component BarKey: KIconButton {
        size: 26
        enabled: root.canNavigate
        focusPolicy: Qt.TabFocus
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        Item {
            id: strip

            Layout.fillWidth: true
            Layout.preferredHeight: 32
            enabled: root.canNavigate

            Flickable {
                id: tabsArea

                x: 6
                width: Math.max(0, Math.min(contentWidth, strip.width - x - newTab.width - 10))
                height: 26
                anchors.verticalCenter: parent.verticalCenter
                contentWidth: tabRow.implicitWidth
                clip: true
                boundsBehavior: Flickable.StopAtBounds

                WheelHandler {
                    onWheel: event => {
                        const step = event.pixelDelta.x || event.pixelDelta.y || (event.angleDelta.x || event.angleDelta.y) / 2;
                        tabsArea.contentX = Math.max(0, Math.min(tabsArea.contentWidth - tabsArea.width, tabsArea.contentX - step));
                    }
                }
                Row {
                    id: tabRow

                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 2
                    objectName: "canvas.browser.tabs"
                    Accessible.id: objectName
                    Accessible.role: Accessible.PageTabList
                    Accessible.name: qsTr("Tabs")

                    add: Transition {
                        NumberAnimation { property: "opacity"; from: 0; to: 1; duration: KodosiTheme.motionFade; easing.type: Easing.OutCubic }
                        NumberAnimation { property: "scale"; from: 0.9; to: 1; duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic }
                    }

                    Repeater {
                        id: tabList

                        model: Models.KeyedList { values: root.tabs }

                        AbstractButton {
                            id: tab

                            required property var modelData
                            required property int index
                            readonly property bool selected: modelData.active
                            readonly property string title: root.tabTitle(modelData)
                            readonly property string favicon: video.icons[modelData.id] || ""

                            function keepInView(): void {
                                if (selected || activeFocus || close.activeFocus)
                                    Qt.callLater(() => {
                                        tabRow.forceLayout();
                                        tabsArea.positionViewAtChild(tab, Flickable.Contain);
                                    });
                            }

                            height: 24
                            implicitWidth: Math.max(80, Math.min(200, tabContent.implicitWidth + 34))
                            focusPolicy: Qt.TabFocus
                            hoverEnabled: true
                            objectName: "canvas.browser.tab." + modelData.id
                            Accessible.id: objectName
                            Accessible.name: title
                            Accessible.role: Accessible.PageTab
                            Accessible.selected: selected
                            ToolTip.text: modelData.address
                            ToolTip.visible: hovered && !close.hovered && ToolTip.text.length > 0
                            ToolTip.delay: Tip.delay
                            Keys.onReturnPressed: clicked()
                            Keys.onEnterPressed: clicked()

                            contentItem: Item {
                                RowLayout {
                                    id: tabContent

                                    x: 8
                                    width: tab.width - 34
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: 6

                                    Item {
                                        Layout.preferredWidth: 14
                                        Layout.preferredHeight: 14
                                        visible: tab.modelData.loading || tab.favicon.length > 0

                                        Spinner {
                                            anchors.centerIn: parent
                                            size: 10
                                            visible: tab.modelData.loading
                                        }
                                        Image {
                                            anchors.fill: parent
                                            visible: !tab.modelData.loading
                                            source: tab.favicon
                                            sourceSize: Qt.size(28, 28)
                                            smooth: true
                                        }
                                    }
                                    PlainLabel {
                                        Layout.fillWidth: true
                                        text: tab.title
                                        color: tab.selected || tab.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                                        font.pixelSize: KodosiTheme.fontFootnote
                                        font.weight: Font.Medium
                                        elide: Text.ElideRight
                                    }
                                }
                            }
                            background: Item {
                                Raised {
                                    anchors.fill: parent
                                    radius: KodosiTheme.radiusXs
                                    opacity: tab.selected ? 1 : 0
                                    visible: opacity > 0

                                    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                                }
                                Rectangle {
                                    anchors.fill: parent
                                    radius: KodosiTheme.radiusXs
                                    color: "transparent"
                                    border.width: tab.visualFocus ? 1.5 : 0
                                    border.color: KodosiTheme.accentStrong
                                }
                            }
                            onClicked: video.step({ kind: "tab", id: modelData.id })
                            onSelectedChanged: keepInView()
                            onActiveFocusChanged: keepInView()
                            onXChanged: keepInView()
                            onWidthChanged: keepInView()
                            Component.onCompleted: keepInView()
                            T.ContextMenu.onRequested: position => {
                                tabMenu.tabId = modelData.id;
                                tabMenu.popupFor(tab, position);
                            }

                            RemoveKey {
                                id: close

                                z: 2
                                anchors.right: parent.right
                                anchors.rightMargin: 5
                                anchors.verticalCenter: parent.verticalCenter
                                size: 16
                                focusPolicy: Qt.TabFocus
                                visible: tab.selected || tab.hovered || tab.activeFocus || activeFocus
                                objectName: "canvas.browser.close." + tab.modelData.id
                                Accessible.name: qsTr("Close tab")
                                onClicked: {
                                    if (visualFocus)
                                        (tabList.itemAt(tab.index + 1) ?? tabList.itemAt(tab.index - 1) ?? newTab).forceActiveFocus(Qt.TabFocusReason);
                                    root.closeTab(tab.modelData.id);
                                }
                                onActiveFocusChanged: tab.keepInView()
                            }
                        }
                    }
                }
            }
            KIconButton {
                id: newTab

                x: tabsArea.x + tabsArea.width + 4
                anchors.verticalCenter: parent.verticalCenter
                glyph: "add"
                size: 26
                Accessible.name: qsTr("New tab")
                objectName: "canvas.browser.newTab"
                onClicked: root.newTab()
            }
            KDialog {
                id: signInHelp

                title: qsTr("Sign-in options")
                standardButtons: Dialog.Ok
                PlainLabel {
                    width: 340
                    wrapMode: Text.WordWrap
                    text: qsTr("Passkeys aren’t available here. On the site, choose another option like a code or approval in its app.")
                        + "\n\n" + (root.browser.ownSignIns === true ? sharedTag.explanation
                            : qsTr("For private sessions, you can copy sign-ins in Settings › Browser on the computer running this session."))
                }
            }
            KMenu {
                id: tabMenu

                property string tabId: ""

                KMenuItem {
                    text: qsTr("Close tab")
                    iconName: "close"
                    onTriggered: root.closeTab(tabMenu.tabId)
                }
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 36
            Layout.leftMargin: 6
            Layout.rightMargin: 6
            spacing: 4

            BarKey { glyph: "chevron-left"; Accessible.name: qsTr("Back"); objectName: "canvas.browser.back"; onClicked: root.steer({ kind: "back" }) }
            BarKey { glyph: "chevron-right"; Accessible.name: qsTr("Forward"); objectName: "canvas.browser.forward"; onClicked: root.steer({ kind: "forward" }) }
            BarKey { glyph: "refresh"; Accessible.name: qsTr("Reload"); objectName: "canvas.browser.reload"; onClicked: root.steer({ kind: "reload" }) }
            KTextField {
                id: address

                readonly property string icon: root.activeTab && !activeFocus ? video.icons[root.activeTab.id] || "" : ""

                Layout.fillWidth: true
                Layout.maximumWidth: 560
                compact: true
                enabled: !root.offline && root.failure.length === 0
                leftPadding: icon.length > 0 ? 30 : 10
                placeholderText: qsTr("Search or enter an address")
                objectName: "canvas.browser.address"
                Accessible.id: objectName
                Accessible.name: qsTr("Address")
                text: root.waitingAddress || root.shownAddress
                onTextChanged: {
                    if (!activeFocus)
                        cursorPosition = 0;
                }
                onAccepted: root.open()
                // What the person types stays when the page moves on. The field follows the page again once they leave it.
                onActiveFocusChanged: text = activeFocus ? text : Qt.binding(() => root.waitingAddress || root.shownAddress)

                Image {
                    anchors.left: parent.left
                    anchors.leftMargin: 9
                    anchors.verticalCenter: parent.verticalCenter
                    width: 16
                    height: 16
                    visible: address.icon.length > 0
                    source: address.icon
                    sourceSize: Qt.size(32, 32)
                    smooth: true
                }
            }
            AbstractButton {
                id: adblockKey

                readonly property bool blocking: root.adblockEnabled && !root.adblockPaused
                readonly property string badgeText: blocking && root.blockedCount > 0
                    ? (root.blockedCount > 99 ? "99+" : String(root.blockedCount)) : ""
                readonly property bool showBadge: badgeText.length > 0
                readonly property bool open: adblockPopover.visible
                readonly property bool lit: hovered && enabled
                readonly property real radius: Math.min(KodosiTheme.radiusMd, 26 * 0.32)
                readonly property color keyBg: open ? KodosiTheme.raised
                    : lit ? KodosiTheme.look.buttonFace(true)
                    : KodosiTheme.sheet

                enabled: root.canNavigate
                activeFocusOnTab: true
                hoverEnabled: true
                implicitWidth: showBadge ? (root.blockedCount > 99 ? 36 : 33) : 26
                implicitHeight: 26
                scale: pressed && enabled ? 0.95 : 1
                objectName: "canvas.browser.adblock"
                Accessible.id: objectName
                Accessible.name: qsTr("Ad blocking")
                Accessible.description: root.adblockStatus
                ToolTip.text: qsTr("Ad blocking")
                ToolTip.visible: hovered && !open
                ToolTip.delay: Tip.delay
                onClicked: adblockPopover.visible ? adblockPopover.close() : adblockPopover.open()

                Behavior on implicitWidth { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                Behavior on scale { NumberAnimation { duration: KodosiTheme.motionHover; easing.type: Easing.OutCubic } }

                contentItem: Item {
                    KIcon {
                        anchors.centerIn: parent
                        anchors.horizontalCenterOffset: adblockKey.showBadge ? -(adblockKey.implicitWidth - 26) * 0.40 : 0
                        anchors.verticalCenterOffset: adblockKey.showBadge ? -0.5 : 0
                        width: 15
                        height: 15
                        name: adblockKey.blocking ? "shield" : "shield-off"
                        solid: adblockKey.open
                        color: !adblockKey.enabled ? KodosiTheme.mix(KodosiTheme.inkFaint, KodosiTheme.sheet, 0.35)
                            : root.adblockPaused ? KodosiTheme.caution
                            : !root.adblockEnabled ? (adblockKey.lit || adblockKey.open ? KodosiTheme.inkMuted : KodosiTheme.inkFaint)
                            : adblockKey.open ? KodosiTheme.accentStrong
                            : adblockKey.lit ? KodosiTheme.ink
                            : KodosiTheme.inkMuted
                    }
                    Rectangle {
                        visible: adblockKey.showBadge
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        anchors.rightMargin: 1.2
                        anchors.bottomMargin: 0.7
                        width: badgeBox.width + 2.6
                        height: badgeBox.height + 2.6
                        radius: 4.3
                        color: adblockKey.keyBg
                    }
                    Rectangle {
                        id: badgeBox

                        visible: adblockKey.showBadge
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        anchors.rightMargin: 2.5
                        anchors.bottomMargin: 2
                        width: Math.max(11, badgeLabel.implicitWidth + 6)
                        height: 11
                        radius: 3
                        color: adblockKey.open ? KodosiTheme.accent : KodosiTheme.lifted
                        border.width: adblockKey.open ? 0 : 0.5
                        border.color: KodosiTheme.hairline

                        PlainLabel {
                            id: badgeLabel

                            anchors.centerIn: parent
                            text: adblockKey.badgeText
                            color: adblockKey.open ? KodosiTheme.accentInk : KodosiTheme.ink
                            font.pixelSize: 9
                            font.weight: Font.Bold
                        }
                    }
                }
                background: Item {
                    Raised {
                        anchors.fill: parent
                        radius: adblockKey.radius
                        opacity: adblockKey.open ? 1 : 0
                        visible: opacity > 0

                        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                    }
                    Bezel {
                        anchors.fill: parent
                        radius: adblockKey.radius
                        quiet: true
                        pressed: adblockKey.pressed
                        fill: KodosiTheme.look.buttonFace(true)
                        opacity: adblockKey.lit && !adblockKey.open ? 1 : 0
                        visible: opacity > 0

                        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionHover } }
                    }
                    Rectangle {
                        anchors.fill: parent
                        radius: adblockKey.radius
                        color: "transparent"
                        border.width: adblockKey.visualFocus ? 1.5 : 0
                        border.color: KodosiTheme.accentStrong
                    }
                }

                KPopover {
                    id: adblockPopover

                    readonly property bool siteMode: root.adblockEnabled && root.pageHost.length > 0

                    x: adblockKey.width - width
                    y: adblockKey.height + 6
                    width: 264
                    padding: 14
                    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent

                    contentItem: ColumnLayout {
                        spacing: 12

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 10

                            Rectangle {
                                Layout.preferredWidth: 28
                                Layout.preferredHeight: 28
                                radius: KodosiTheme.radiusSm
                                color: !root.adblockEnabled ? KodosiTheme.well
                                    : root.adblockPaused ? KodosiTheme.cautionSoft
                                    : KodosiTheme.readySoft

                                KIcon {
                                    anchors.centerIn: parent
                                    width: 14
                                    height: 14
                                    name: root.adblockEnabled && !root.adblockPaused ? "shield" : "shield-off"
                                    solid: root.adblockEnabled
                                    color: !root.adblockEnabled ? KodosiTheme.inkFaint
                                        : root.adblockPaused ? KodosiTheme.caution
                                        : KodosiTheme.ready
                                }
                            }
                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: 1

                                PlainLabel {
                                    Layout.fillWidth: true
                                    text: root.adblockEnabled && root.pageHost.length > 0 ? root.pageHost : qsTr("Ad blocking")
                                    color: KodosiTheme.ink
                                    font.pixelSize: KodosiTheme.fontFootnote
                                    font.weight: Font.DemiBold
                                    elide: Text.ElideMiddle
                                }
                                PlainLabel {
                                    Layout.fillWidth: true
                                    text: root.adblockStatus
                                    color: root.adblockPaused ? KodosiTheme.caution : KodosiTheme.inkMuted
                                    font.pixelSize: KodosiTheme.fontCaption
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

                                PlainLabel {
                                    Layout.fillWidth: true
                                    text: adblockPopover.siteMode ? qsTr("Block on this site") : qsTr("Block ads and trackers")
                                    color: KodosiTheme.ink
                                    font.pixelSize: KodosiTheme.fontFootnote
                                    font.weight: Font.Medium
                                    elide: Text.ElideRight
                                }
                                KSwitch {
                                    on: adblockPopover.siteMode ? !root.adblockPaused : root.adblockEnabled
                                    objectName: adblockPopover.siteMode ? "canvas.browser.adblock.site" : "canvas.browser.adblock.global"
                                    Accessible.id: objectName
                                    Accessible.name: adblockPopover.siteMode ? qsTr("Block on this site") : qsTr("Block ads and trackers")
                                    onSwitched: wanted => video.step({ kind: "adblock", enabled: wanted, site: adblockPopover.siteMode })
                                }
                            }
                        }
                        Rectangle {
                            Layout.fillWidth: true
                            visible: root.pageHost.length > 0
                            implicitHeight: 1
                            color: KodosiTheme.hairline
                            opacity: 0.6
                        }
                        RowLayout {
                            Layout.fillWidth: true
                            visible: root.pageHost.length > 0
                            spacing: 8

                            AbstractButton {
                                id: offEverywhere

                                visible: root.adblockEnabled
                                hoverEnabled: true
                                activeFocusOnTab: true
                                objectName: "canvas.browser.adblock.offEverywhere"
                                Accessible.id: objectName
                                Accessible.name: qsTr("Turn off everywhere")
                                onClicked: video.step({ kind: "adblock", enabled: false, site: false })

                                contentItem: PlainLabel {
                                    text: qsTr("Turn off everywhere")
                                    color: offEverywhere.hovered ? KodosiTheme.ink : KodosiTheme.inkMuted
                                    font.pixelSize: KodosiTheme.fontCaption
                                    font.weight: Font.Medium
                                }
                                background: null
                            }
                            Item { Layout.fillWidth: true }
                            PlainLabel {
                                text: qsTr("Reloads page")
                                color: KodosiTheme.inkFaint
                                font.pixelSize: KodosiTheme.fontCaption
                            }
                        }
                    }
                }
            }
            KIconButton {
                id: sound

                glyph: "speaker"
                size: 26
                active: video.listening
                open: video.waitingForSound && (soundDelay.running || soundHint.running)
                enabled: video.listening || (root.canNavigate && root.parts.selection != null)
                Accessible.name: active ? qsTr("Mute on this device") : qsTr("Turn on sound on this device")
                objectName: "canvas.browser.sound"
                onClicked: video.toggleSound()
            }
            KIconButton {
                id: signIns

                glyph: "key"
                size: 26
                enabled: root.canNavigate
                Accessible.name: qsTr("Sign-in options")
                objectName: "canvas.browser.signIns"
                open: signInHelp.visible
                onClicked: signInHelp.open()
            }
            Tag {
                id: sharedTag

                readonly property string explanation: qsTr("This session is shared, so its browser has its own sign-ins, apart from yours. Everyone in the session uses them.")

                visible: root.browser.ownSignIns === true
                text: qsTr("Shared")
                iconName: "shared.fill"
                objectName: "canvas.browser.shared"
                Accessible.role: Accessible.StaticText
                Accessible.name: text
                Accessible.description: explanation
                ToolTip.visible: sharedHover.hovered
                ToolTip.text: explanation
                ToolTip.delay: Tip.delay

                HoverHandler { id: sharedHover }
            }
            RowLayout {
                Layout.fillWidth: true
                Layout.minimumWidth: 80
                visible: !!root.browser.last
                spacing: 5

                AgentMark { kind: Models.DesktopSettings.agentNamed(root.browser.last ? root.browser.last.agent : ""); size: 14 }
                PlainLabel {
                    Layout.fillWidth: true
                    text: root.browser.last ? root.browser.last.agent + " · " + root.browser.last.words : ""
                    color: KodosiTheme.inkMuted
                    font.pixelSize: KodosiTheme.fontCaption
                    elide: Text.ElideMiddle
                }
            }
        }
        Rectangle {
            id: surface

            Layout.fillWidth: true
            Layout.fillHeight: true
            color: root.pictured ? KodosiTheme.darkLook.terminal : KodosiTheme.sheet
            activeFocusOnTab: true
            Keys.enabled: !prompts.current
            objectName: "canvas.browser.page"
            Accessible.id: objectName
            Accessible.role: Accessible.Graphic
            Accessible.name: root.activeTab ? root.activeTab.title || root.activeTab.address : qsTr("Shared browser")

            Behavior on color { ColorAnimation { duration: KodosiTheme.motionFade } }

            onActiveFocusChanged: {
                if (!activeFocus && root.live)
                    video.step({ kind: "cancelInput" });
            }
            Keys.onPressed: event => {
                if (!root.pictured || root.missedClick)
                    return;
                pointer.shown = null;
                highlight.dismiss();
                if (event.matches(StandardKey.Paste)) {
                    video.paste();
                    event.accepted = true;
                    return;
                }
                event.accepted = video.key(event.key, event.text, event.modifiers, true);
            }
            Keys.onReleased: event => {
                if (!event.matches(StandardKey.Paste))
                    event.accepted = video.key(event.key, event.text, event.modifiers, false);
            }

            Models.BrowserVideo {
                id: video

                onPasteTooLarge: notice.show(false)

                anchors.fill: parent
                documents: Models.CanvasDocuments
                canvas: Models.Canvas
                sessionId: root.sessionId
                offline: root.offline
                active: root.visible && !root.browser.problem && KodosiTheme.shown
                rest: root.live ? 0 : 1
                opacity: root.pictured && !root.blank ? 1 : 0
                visible: opacity > 0

                Behavior on rest { NumberAnimation { duration: KodosiTheme.motionFade } }
                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
            }
            KIcon {
                anchors.centerIn: parent
                width: 34
                height: 34
                visible: root.pictured && root.blank && root.browserState === "awake"
                name: "browser-a"
                color: KodosiTheme.alpha(KodosiTheme.darkLook.inkFaint, 0.6)
            }
            ClipboardNote {
                id: notice
                objectName: "canvas.browser.clipboard"
            }
            VideoCover {
                anchors.fill: parent
                showing: root.showing
                computer: root.computer
                failure: qsTr("Can't show the page")
                problem: root.failure || video.problem
                objectName: "canvas.browser.cover"
                onRetried: {
                    if (root.failure.length > 0)
                        Models.Canvas.wake(root.sessionId);
                    else
                        video.retry();
                }
            }
            MouseArea {
                anchors.fill: parent
                enabled: root.pictured && !root.live
                acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton

                onPressed: {
                    surface.forceActiveFocus();
                    root.missedClick = true;
                }
            }
            MouseArea {
                anchors.fill: parent
                enabled: root.live && !prompts.current
                acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
                hoverEnabled: true
                cursorShape: root.cursor(root.parts.shape || "")

                onPressed: mouse => {
                    surface.forceActiveFocus();
                    pointer.shown = null;
                    highlight.dismiss();
                    root.press(mouse);
                }
                onReleased: mouse => video.pointer("release", mouse.x, mouse.y, mouse.button, root.clicks, mouse.modifiers)
                onCanceled: video.step({ kind: "cancelInput" })
                onPositionChanged: mouse => {
                    const held = mouse.buttons & Qt.LeftButton ? Qt.LeftButton : mouse.buttons & Qt.RightButton ? Qt.RightButton
                        : mouse.buttons & Qt.MiddleButton ? Qt.MiddleButton : Qt.NoButton;
                    video.pointer("move", mouse.x, mouse.y, held, 0, mouse.modifiers);
                }
                onWheel: wheel => {
                    pointer.shown = null;
                    highlight.dismiss();
                    video.wheel(wheel.x, wheel.y, wheel.pixelDelta, wheel.angleDelta, wheel.phase, wheel.modifiers);
                }
            }
            Item {
                id: highlight

                readonly property var current: root.browser.highlight || null
                readonly property string highlightKey: current ? JSON.stringify(current) : ""
                property var shown: null
                property var dismissedAt: null
                property rect box: Qt.rect(0, 0, 0, 0)
                property bool animateBox: false
                readonly property string kind: Models.DesktopSettings.agentNamed(shown ? shown.agent : "")

                function dismiss(): void {
                    if (shown)
                        dismissedAt = shown.at;
                    shown = null;
                }

                function place(item, glide): bool {
                    if (!item)
                        return false;
                    const topLeft = video.viewPoint(item.x, item.y);
                    const bottomRight = video.viewPoint(item.x + item.width, item.y + item.height);
                    if (topLeft === undefined || topLeft === null || bottomRight === undefined || bottomRight === null)
                        return false;
                    animateBox = glide && shown !== null && !KodosiTheme.reduceMotion;
                    box = Qt.rect(topLeft.x, topLeft.y, bottomRight.x - topLeft.x, bottomRight.y - topLeft.y);
                    return true;
                }

                function update(): void {
                    if (!current || current.at === dismissedAt) {
                        shown = null;
                        return;
                    }
                    if (!place(current, true))
                        return;
                    shown = current;
                }

                anchors.fill: parent
                enabled: false
                opacity: shown && root.pictured ? 1 : 0
                visible: opacity > 0
                Accessible.ignored: true
                Component.onCompleted: update()
                onHighlightKeyChanged: update()
                onWidthChanged: if (shown) place(shown, false)
                onHeightChanged: if (shown) place(shown, false)

                Connections {
                    target: root
                    function onPicturedChanged(): void {
                        if (root.pictured)
                            highlight.update();
                    }
                    function onPartsChanged(): void {
                        if (highlight.shown)
                            highlight.place(highlight.shown, false);
                        else if (highlight.current)
                            highlight.update();
                    }
                }

                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
                Behavior on box {
                    enabled: highlight.animateBox
                    PropertyAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic }
                }
                CanvasPointer {
                    targetRect: highlight.box
                    pointing: true
                    badge: AgentMark {
                        kind: highlight.kind
                        size: 18
                        working: false
                    }
                }
            }
            Item {
                id: pointer

                readonly property var doing: root.browser.doing || null
                readonly property string doingKey: doing ? JSON.stringify(doing) : ""
                readonly property bool highlighted: !!root.browser.highlight
                readonly property string page: root.activeTab ? root.activeTab.address || "" : ""
                property var shown: null
                property real atX: 0
                property real atY: 0
                readonly property string kind: Models.DesktopSettings.agentNamed(shown ? shown.agent : "")

                function place(): void {
                    if (!doing || !doing.point || highlighted)
                        return;
                    const at = video.viewPoint(doing.point.x, doing.point.y);
                    if (at === undefined || at === null)
                        return;
                    glide.enabled = shown !== null;
                    atX = at.x;
                    atY = at.y;
                    shown = doing;
                    if (doing.kind === "click")
                        arrow.click();
                }

                anchors.fill: parent
                enabled: false
                opacity: shown ? 1 : 0
                visible: opacity > 0
                Accessible.ignored: true
                onDoingKeyChanged: doing ? place() : leave.restart()
                onHighlightedChanged: if (highlighted) shown = null
                onPageChanged: shown = null

                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }

                Timer {
                    id: leave

                    interval: 1000
                    onTriggered: {
                        if (!root.browser.doing)
                            pointer.shown = null;
                    }
                }
                Behavior on atX { id: glide; NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                Behavior on atY { enabled: glide.enabled; NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
                CanvasPointer {
                    id: arrow
                    targetRect: Qt.rect(pointer.atX, pointer.atY, 0, 0)
                    pressed: !!pointer.shown && root.browser.doing?.kind === "click"
                    badge: AgentMark {
                        kind: pointer.kind
                        size: 18
                        working: root.browser.doing !== undefined && root.browser.doing !== null
                    }
                }
            }
            Repeater {
                model: video.pointers.length

                CanvasPointer {
                    id: person
                    required property int index
                    readonly property var peer: video.pointers[index]
                    readonly property var at: peer && video.width && video.height && root.parts.width && root.parts.height
                        ? video.viewPoint(peer.x, peer.y) : null

                    targetRect: Qt.rect(at?.x ?? 0, at?.y ?? 0, 0, 0)
                    visible: !!at
                    tint: peer ? Identity.personTint(peer.person) : "transparent"
                    badge: Rectangle {
                        width: Math.min(name.implicitWidth + 10, Math.max(0, person.width - 8))
                        height: name.implicitHeight + 2
                        radius: height / 2
                        color: person.tint
                        PlainLabel {
                            id: name
                            anchors.centerIn: parent
                            width: Math.max(0, parent.width - 10)
                            text: person.peer ? person.peer.name : ""
                            color: KodosiTheme.onTint
                            font.pixelSize: KodosiTheme.fontCaption
                            elide: Text.ElideRight
                        }
                    }
                }
            }
            Timer {
                id: soundDelay

                interval: 1000
                running: video.waitingForSound
                onTriggered: soundHint.restart()
            }
            Timer {
                id: soundHint

                interval: 4000
            }
            PlainLabel {
                anchors.top: parent.top
                anchors.topMargin: 12
                anchors.horizontalCenter: parent.horizontalCenter
                width: Math.max(0, Math.min(implicitWidth, parent.width - 24))
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                leftPadding: 16
                rightPadding: 16
                topPadding: 9
                bottomPadding: 9
                font.pixelSize: KodosiTheme.fontFootnote
                text: qsTr("If there’s no sound, pause the video and play it again.")
                opacity: root.live && video.waitingForSound && !soundDelay.running && soundHint.running ? 1 : 0
                visible: opacity > 0
                background: Raised { radius: 16; fill: KodosiTheme.lifted; elevation: 2 }

                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
            }
            KMenu {
                id: pageMenu

                readonly property var list: root.parts.menu || null
                readonly property var context: list ? list.context || null : null
                readonly property string shown: list ? JSON.stringify(list) : ""

                function choose(choice: var): void {
                    video.step(choice === undefined ? { kind: "choose", menu: list.id } : { kind: "choose", menu: list.id, choice: choice });
                }

                onShownChanged: {
                    if (!list) {
                        close();
                        return;
                    }
                    const at = video.viewPoint(list.x, list.y);
                    popup(video, at ? at.x : video.width / 2, at ? at.y : video.height / 3);
                    currentIndex = (list.items || []).findIndex(item => item.chosen);
                }
                onClosed: {
                    if (list)
                        choose();
                }

                Instantiator {
                    model: pageMenu.list ? pageMenu.list.items : []
                    onObjectAdded: (index, item) => pageMenu.insertItem(index, item)
                    onObjectRemoved: (index, item) => pageMenu.removeItem(item)
                    delegate: KMenuItem {
                        required property var modelData
                        required property int index

                        text: modelData.label
                        enabled: modelData.enabled
                        iconName: modelData.chosen ? "check" : ""
                        onTriggered: pageMenu.choose(index)
                    }
                }
                KMenuItem {
                    text: qsTr("Copy")
                    iconName: "copy"
                    visible: !!pageMenu.context
                    enabled: !!pageMenu.context && pageMenu.context.selection.length > 0
                    onTriggered: pageMenu.choose(0)
                }
                KMenuItem {
                    text: qsTr("Copy link")
                    iconName: "link"
                    visible: !!pageMenu.context && !!pageMenu.context.link
                    onTriggered: pageMenu.choose(1)
                }
                KMenuItem {
                    text: qsTr("Paste")
                    iconName: "paste"
                    visible: !!pageMenu.context
                    onTriggered: video.paste(pageMenu.list.id)
                }
                MenuSeparator {
                    visible: ask.visible || save.visible
                    height: visible ? implicitHeight : 0
                    contentItem: Rectangle { implicitHeight: 1; color: KodosiTheme.hairline }
                }
                KMenuItem {
                    id: ask

                    text: root.askTitle
                    iconName: "message-agent"
                    visible: !!pageMenu.context && root.askTitle.length > 0
                    onTriggered: {
                        const words = pageMenu.context.selection || pageMenu.context.link || "";
                        pageMenu.choose();
                        root.asking(words);
                    }
                }
                KMenuItem {
                    id: save

                    text: qsTr("Save to Notes")
                    iconName: "notes"
                    visible: !!pageMenu.context && Models.Notes.open
                    enabled: !!pageMenu.context && pageMenu.context.selection.length > 0
                    onTriggered: {
                        const words = pageMenu.context.selection;
                        pageMenu.choose();
                        Models.Notes.add(words);
                    }
                }
            }
            Repeater {
                id: prompts

                // One delegate owns the question, its answer and the pending button press.
                readonly property string current: root.parts.dialog?.id ?? ""
                onCurrentChanged: {
                    // The card gives the keyboard back.
                    if (itemAt(0)?.activeFocus)
                        (root.typedIn ?? surface).forceActiveFocus();
                    model = current ? [root.parts.dialog] : [];
                }

                delegate: FocusScope {
                    id: pageDialog

                    required property var modelData
                    // Chromium asks to leave in English.
                    readonly property string message: modelData.kind === "beforeunload" ? qsTr("Leave this page? Your changes could be lost.")
                        : modelData.message

                    function reply(accept: bool): void {
                        if (modelData.id !== prompts.current)
                            return;
                        const step = { kind: "dialog", id: modelData.id, accept: accept };
                        if (accept && answer.visible)
                            step.text = answer.text;
                        video.step(step);
                    }

                    anchors.centerIn: parent
                    width: Math.max(0, Math.min(340, parent.width - 32))
                    height: Math.min(column.implicitHeight + 28, Math.max(0, parent.height - 16))
                    Accessible.role: Accessible.Dialog
                    Accessible.name: modelData.origin
                    Accessible.description: message
                    Keys.onEscapePressed: reply(modelData.kind === "alert")
                    Component.onCompleted: {
                        if (!surface.activeFocus && Date.now() - root.steeredAt > 2000)
                            return;
                        root.typedIn = root.Window.activeFocusItem;
                        scroll.forceActiveFocus();
                    }

                    Rectangle {
                        anchors.fill: parent
                        radius: KodosiTheme.radiusMd
                        color: KodosiTheme.lifted
                    }
                    ColumnLayout {
                        id: column

                        anchors.fill: parent
                        anchors.margins: 14
                        spacing: 10

                        KScrollView {
                            id: scroll

                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            Layout.preferredHeight: words.implicitHeight
                            contentWidth: availableWidth
                            rightPadding: 9
                            clip: true
                            ScrollBar.vertical.active: contentHeight > availableHeight
                            ScrollBar.vertical.minimumSize: Math.min(1, 16 / Math.max(1, height))

                            Column {
                                id: words

                                width: scroll.availableWidth
                                spacing: 6
                                PlainLabel {
                                    width: parent.width
                                    text: pageDialog.modelData.origin
                                    visible: text.length > 0
                                    wrapMode: Text.WrapAnywhere
                                    font.weight: Font.DemiBold
                                }
                                PlainLabel {
                                    width: parent.width
                                    text: pageDialog.message
                                    wrapMode: Text.Wrap
                                }
                            }
                        }
                        KTextField {
                            id: answer

                            Layout.fillWidth: true
                            visible: pageDialog.modelData.kind === "prompt"
                            text: pageDialog.modelData.text
                            Accessible.name: pageDialog.message
                            onAccepted: pageDialog.reply(true)
                        }
                        RowLayout {
                            Layout.alignment: Qt.AlignRight

                            KButton {
                                visible: pageDialog.modelData.kind !== "alert"
                                text: qsTr("Cancel")
                                onClicked: pageDialog.reply(false)
                            }
                            KButton {
                                text: qsTr("OK")
                                variant: KButton.Primary
                                onClicked: pageDialog.reply(true)
                            }
                        }
                    }
                }
            }
            EmptyState {
                anchors.centerIn: parent
                width: Math.min(320, parent.width - 32)
                visible: root.showing === "getting"
                title: qsTr("Getting the browser, %1%").arg(root.browser.getting ?? 0)
                art: KIcon {
                    width: 28
                    height: 28
                    name: "browser-a"
                    color: KodosiTheme.inkMuted
                }
            }
        }
    }
}
