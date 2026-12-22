pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property string sessionId
    /// The canvas covers the session.
    property bool wide: false
    /// The stage holds the session beside the canvas, so the session's menu offers the canvas more room.
    property bool widens: false
    property bool chatting: false
    property bool projectEmbedded: false
    property bool zoomedSession: false
    required property var session
    readonly property bool dosi: session.dosi === true
    readonly property Look look: dosi ? KodosiTheme.look : KodosiTheme.lookNamed(session.look)
    readonly property var canvas: session.canvas || null
    readonly property var files: canvas ? canvas.items || [] : []
    readonly property string currentKey: Models.Canvas.revision >= 0 && canvas ? Models.Canvas.current(sessionId) : ""
    readonly property bool emptyFiles: Models.Canvas.revision >= 0 && Models.Canvas.showsEmptyFiles(sessionId)
    readonly property string section: currentKey === "browser" || currentKey === "screen" ? currentKey
        : currentKey.length > 0 ? "files" : ""
    readonly property bool shelf: section === "files" && Models.Canvas.revision >= 0 && Models.Canvas.showsShelf(sessionId)
    readonly property var current: currentKey === "browser" && canvas && canvas.browser ? { key: "browser", kind: "browser", browser: canvas.browser }
        : currentKey === "screen" && canvas && canvas.screen ? { key: "screen", kind: "screen" }
        : files.filter(item => item.key === currentKey).map(item => ({ key: item.key, kind: item.kind, title: item.name,
            missing: item.missing === true, item: item }))[0] || null
    readonly property string documentView: current ? liveView(current.item) : ""
    readonly property string loadKey: current && current.item && !current.missing && documentView.length === 0
        ? current.key + "\n" + current.item.revision : ""
    readonly property bool local: session.kind === "local"
    readonly property bool hostOffline: session.kind === "remote" && session.status === "offline"
    readonly property bool screenShared: !!canvas && !!canvas.screen && canvas.screen.shared === true
    readonly property bool agent: Models.DesktopSettings.agentOf(session.program || "") !== "shell"
    readonly property bool asks: session.canControl === true && (dosi || agent)
    readonly property string askTitle: !asks ? ""
        : qsTr("Ask %1 about this").arg(dosi ? "Dosi" : Models.DesktopSettings.agentLabel(session.program))
    property string readyKey: ""
    property string placedKey: ""
    property int readyCount: 0
    property string failure: ""
    property bool revealed: false

    signal widen(bool wide)
    signal hide()
    signal asked()
    signal inspectSessionRequested(string sessionId)
    signal shareSessionRequested(string sessionId)
    signal closeRequested()
    signal findRequested()

    function markSeen(): void {
        if (visible && currentKey.length > 0)
            Models.Canvas.saw(sessionId, currentKey);
    }
    function load(): void {
        failure = "";
        if (!current || !current.item || current.missing || documentView.length > 0)
            return;
        if (readyKey !== current.key)
            readyKey = "";
        if (Models.Canvas.load(sessionId, current.key)) {
            readyKey = current.key;
            ++readyCount;
        }
    }
    function liveView(item: var): string {
        return item && item.missing !== true && Models.CanvasWeb.available
            && Models.DesktopSettings.shownViews[item.view] === true ? item.view : "";
    }
    function placeDocument(): void {
        const key = visible && !shelf && documentView.length > 0 ? currentKey : "";
        if (key === placedKey)
            return;
        if (placedKey.length > 0)
            DocumentViews.hide(sessionId, placedKey, documentPlace);
        placedKey = key;
        if (key.length > 0)
            DocumentViews.show(sessionId, key, documentView, documentPlace);
    }
    function renewView(): void {
        if (body.item && body.key !== currentKey) {
            body.active = false;
            body.active = true;
        }
    }
    function ask(key: string): void {
        const owner = root;
        const send = words => {
            if (owner && owner.visible && owner.currentKey === key)
                owner.askAbout(key, words);
        };
        const page = body.item as CanvasPage;
        if (key === root.placedKey)
            DocumentViews.selection(root.sessionId, key, send);
        else if (page && key === root.currentKey)
            page.selection(send);
        else
            root.askAbout(key, "");
    }
    function askAbout(key: string, words: string): void {
        const question = Models.Canvas.question(root.sessionId, key, words);
        if (root.dosi)
            Models.Dosi.ask(question);
        else if (root.chatting && !!root.session.face)
            Models.Chats.chat(root.sessionId).write(question);
        else if (!Models.SessionActions.input(root.sessionId, question))
            return;
        root.asked();
    }
    function openFileMenu(file: var, source: Item, position: point): void {
        fileMenu.item = file;
        fileMenu.popupFor(source, position);
    }

    objectName: "canvas." + sessionId
    onVisibleChanged: {
        Qt.callLater(placeDocument);
        if (visible)
            Qt.callLater(markSeen);
    }
    onDocumentViewChanged: Qt.callLater(placeDocument)
    onShelfChanged: Qt.callLater(placeDocument)
    Component.onCompleted: {
        placeDocument();
        revealed = true;
    }
    Component.onDestruction: {
        if (placedKey.length > 0)
            DocumentViews.hide(sessionId, placedKey, documentPlace);
    }
    Accessible.id: objectName
    Accessible.role: Accessible.Pane
    Accessible.name: qsTr("Canvas of %1").arg(session.name || qsTr("Session"))

    onLoadKeyChanged: load()
    onCurrentKeyChanged: {
        Qt.callLater(placeDocument);
        Qt.callLater(renewView);
        Qt.callLater(markSeen);
    }

    Connections {
        function onChanged() {
            Qt.callLater(root.markSeen);
        }
        function onLoaded(id: string, key: string) {
            if (id === root.sessionId && root.current && key === root.current.key) {
                root.readyKey = key;
                ++root.readyCount;
            }
        }
        function onFailed(id: string, key: string, message: string) {
            if (id === root.sessionId && root.current && key === root.current.key) {
                root.readyKey = "";
                root.failure = message;
            }
        }
        function onLinkQuestionRequested(id: string, link: url, target: string) {
            if (id === root.sessionId)
                linkReview.ask(link, target);
        }
        function onLinkRefused(id: string, target: string, reason: string) {
            if (id === root.sessionId)
                linkReview.refuse(target, reason);
        }

        target: Models.Canvas
    }
    LinkDialog {
        id: linkReview
        objectName: "canvas.linkReview"
        trust: qsTr("The link comes from a canvas. Open it only if you trust it.")

        onCopyRequested: target => Models.DesktopFiles.copyText(target)
    }
    HoverHandler { id: hover }
    DropArea {
        anchors.fill: parent
        keys: ["text/uri-list"]
        onDropped: drop => {
            Models.AppState.addFiles(root.sessionId, drop.urls);
            drop.accept(Qt.CopyAction);
        }
    }
    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 38
            Layout.leftMargin: root.wide ? 7 : 17
            Layout.rightMargin: 6
            spacing: 6

            Item {
                id: lead

                Layout.fillWidth: true
                implicitHeight: 30
                opacity: root.dosi || root.revealed ? 1 : 0

                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

                Row {
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 8

                    Row {
                        id: owner

                        anchors.verticalCenter: parent.verticalCenter
                        visible: root.wide && !root.dosi
                        spacing: 8

                        AgentMark {
                            anchors.verticalCenter: parent.verticalCenter
                            program: root.session.program || ""
                            size: 20
                            session: root.session
                        }
                        PlainLabel {
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.min(implicitWidth, 160)
                            text: root.session.name || ""
                            color: root.look.ink
                            font.weight: Font.DemiBold
                            elide: Text.ElideRight
                        }
                    }
                    CanvasSwitch {
                        anchors.verticalCenter: parent.verticalCenter
                        session: root.session
                        look: root.look
                        chosen: root.emptyFiles ? "files" : root.section
                        named: true
                        room: lead.width - (owner.visible ? owner.width + parent.spacing : 0)
                            - (computer.visible ? computer.width + parent.spacing : 0)
                        identifier: root.dosi ? "canvas.key" : "stage.tile." + root.sessionId + ".canvas"
                        onPicked: section => Models.Canvas.show(root.sessionId, section)
                    }
                    KPicker {
                        id: computer

                        anchors.verticalCenter: parent.verticalCenter
                        visible: root.dosi && values.length > 1
                        objectName: "dosi.canvas.computer"
                        Accessible.name: qsTr("Computer")
                        values: root.dosi ? Models.Sessions.dosiCanvases.map(canvas => ({ value: canvas.computerId, label: canvas.hostLabel })) : []
                        current: root.session.computerId || ""
                        onPicked: value => Models.DesktopState.dosiCanvasComputer = value
                    }
                }
            }
            KIconButton {
                glyph: "canvas"
                size: 26
                terminalLook: root.look
                active: true
                opacity: root.dosi && !hover.hovered ? 0.6 : 1
                Accessible.id: objectName
                Accessible.name: qsTr("Hide canvas")
                objectName: "canvas.hide"
                onClicked: root.hide()

                Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionHover } }
            }
            Rectangle {
                visible: !root.dosi
                Layout.preferredWidth: 1
                Layout.preferredHeight: 14
                color: KodosiTheme.alpha(root.look.hairline, 0.8)
            }
            SessionKeys {
                visible: !root.dosi
                session: root.session
                sessionId: root.sessionId
                look: root.look
                identifier: "stage.tile." + root.sessionId
                chatting: root.chatting
                projectEmbedded: root.projectEmbedded
                zoomed: root.zoomedSession
                canvasWidens: root.widens
                canvasWide: root.wide
                onWidenRequested: wide => root.widen(wide)
                onShareRequested: root.shareSessionRequested(root.sessionId)
                onInspectRequested: root.inspectSessionRequested(root.sessionId)
                onFindRequested: root.findRequested()
                onCloseRequested: root.closeRequested()
            }
        }
        Rectangle {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.topMargin: 3
            Layout.leftMargin: 5
            Layout.rightMargin: 5
            Layout.bottomMargin: 5
            radius: KodosiTheme.radiusSm
            color: KodosiTheme.sheet
            clip: true
            opacity: root.dosi || root.revealed ? 1 : 0

            Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }

            ColumnLayout {
                anchors.fill: parent
                spacing: 0

                CanvasFilesRow {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 32
                    Layout.leftMargin: 6
                    Layout.rightMargin: 6
                    visible: root.section === "files"
                    sessionId: root.sessionId
                    files: root.files
                    currentKey: root.currentKey
                    shelf: root.shelf
                    canControl: root.session.canControl === true
                    onMenuRequested: (file, source, position) => root.openFileMenu(file, source, position)
                }
                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 1
                    visible: root.section === "files"
                    color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
                }
                Item {
                    Layout.fillWidth: true
                    Layout.fillHeight: true

                    CanvasShelf {
                        anchors.fill: parent
                        visible: root.shelf
                        sessionId: root.sessionId
                        files: root.files
                        onMenuRequested: (file, source, position) => root.openFileMenu(file, source, position)
                    }
                    Item {
                        id: documentPlace

                        anchors.fill: parent
                        visible: root.placedKey.length > 0
                    }
                    Loader {
                        id: body

                        property string key: ""

                        anchors.fill: parent
                        visible: !root.shelf
                        sourceComponent: !root.current || root.documentView.length > 0 ? null
                            : root.current.kind === "browser" ? browserView
                            : root.current.kind === "screen" ? (root.local ? hereScreenView : screenView)
                            : root.current.missing ? missingView
                            : root.readyKey !== root.current.key ? (root.failure.length > 0 ? failureView : loadingView)
                            : root.current.kind === "picture" ? pictureView
                            : FileKinds.isDocument(root.current.kind) || !Models.CanvasWeb.available ? fileView
                            : pageView
                        onLoaded: key = root.currentKey
                    }
                    Spinner {
                        id: opening

                        anchors.centerIn: parent
                        size: 18
                        visible: !root.current && Models.Canvas.revision >= 0 && Models.Canvas.opens(root.sessionId)
                    }
                    Column {
                        anchors.centerIn: parent
                        spacing: 10
                        visible: root.dosi && !root.emptyFiles && !root.current && !opening.visible

                        DosiFace {
                            anchors.horizontalCenter: parent.horizontalCenter
                            size: 44
                            mood: root.session.canControl === true ? "resting" : "off"
                            still: true
                        }
                        PlainLabel {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: root.session.canControl === true ? qsTr("The canvas shows nothing.")
                                : root.hostOffline ? qsTr("%1 is offline").arg(root.session.hostLabel || "") : qsTr("Connecting")
                            color: KodosiTheme.inkMuted
                        }
                    }
                    Column {
                        anchors.centerIn: parent
                        width: Math.min(parent.width - 32, 360)
                        spacing: 14
                        visible: (!root.dosi || root.emptyFiles) && !root.current && !opening.visible

                        KIcon {
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: 30
                            height: 30
                            name: root.emptyFiles ? "stack" : "canvas"
                            color: KodosiTheme.inkFaint
                        }
                        PlainLabel {
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: root.emptyFiles ? qsTr("No files yet") : qsTr("The canvas shows nothing.")
                            color: KodosiTheme.inkMuted
                        }
                        Flow {
                            anchors.horizontalCenter: parent.horizontalCenter
                            width: root.emptyFiles ? addFile.implicitWidth : parent.width
                            visible: root.session.canControl === true
                            spacing: 8

                            KButton {
                                id: addFile

                                compact: true
                                iconName: "doc-add"
                                text: qsTr("Add a file…")
                                objectName: "canvas.files.add"
                                Accessible.id: objectName
                                onClicked: Models.DesktopFiles.requestFiles(root.sessionId)
                            }
                            KButton {
                                visible: !root.emptyFiles
                                compact: true
                                iconName: "browser-a"
                                text: qsTr("Open Browser")
                                onClicked: Models.Canvas.show(root.sessionId, "browser")
                            }
                            KButton {
                                visible: !root.emptyFiles && root.session.showsScreen === true
                                compact: true
                                iconName: "display"
                                text: qsTr("Open Screen")
                                onClicked: Models.Canvas.show(root.sessionId, "screen")
                            }
                        }
                    }
                }
            }
        }
    }
    KMenu {
        id: fileMenu

        property var item: null

        KMenuItem {
            text: qsTr("Save a copy")
            iconName: "save"
            visible: !!fileMenu.item && fileMenu.item.missing !== true
            onTriggered: Models.Canvas.saveCopy(root.sessionId, fileMenu.item.key)
        }
        KMenuItem {
            text: qsTr("Show in folder")
            iconName: "folder"
            visible: root.local && !!fileMenu.item && fileMenu.item.missing !== true
            onTriggered: Models.DesktopFiles.showInFolder(fileMenu.item.recoveredPath || fileMenu.item.key)
        }
        KMenuItem {
            text: root.askTitle
            iconName: "message-agent"
            visible: root.asks
            onTriggered: root.ask(fileMenu.item.key)
        }
        KMenuItem {
            text: qsTr("Remove from canvas")
            iconName: "close"
            onTriggered: Models.Canvas.remove(root.sessionId, fileMenu.item.key)
        }
        KMenuItem {
            text: qsTr("Remove all from canvas")
            iconName: "close"
            visible: root.files.length > 1
            onTriggered: Models.Canvas.removeAll(root.sessionId)
        }
        MenuSeparator {
            visible: trashItem.visible
            contentItem: Rectangle { implicitHeight: 1; color: KodosiTheme.hairline }
        }
        KMenuItem {
            id: trashItem

            text: qsTr("Move to trash")
            iconName: "trash"
            destructive: true
            visible: !!fileMenu.item && fileMenu.item.missing !== true
            onTriggered: Models.Canvas.trash(root.sessionId, fileMenu.item.key)
        }
    }
    Component {
        id: browserView

        CanvasBrowser {
            sessionId: root.sessionId
            browser: root.current.browser
            computer: root.session.hostLabel || ""
            offline: root.hostOffline
            askTitle: root.askTitle
            onAsking: words => root.askAbout("browser", words)
        }
    }
    Component {
        id: screenView

        CanvasScreen {
            sessionId: root.sessionId
            computer: root.session.hostLabel || ""
            shared: root.screenShared
            offline: root.hostOffline
        }
    }
    Component {
        id: hereScreenView

        Item {
            EmptyState {
                anchors.centerIn: parent
                width: Math.min(340, parent.width - 32)
                title: qsTr("This computer's screen")
                message: root.screenShared ? qsTr("Your other devices show it on this canvas.") : qsTr("Sharing is off")
                objectName: "canvas.screen.here"
                art: IconWell { iconName: "display" }

                KButton {
                    visible: !root.screenShared
                    text: qsTr("Turn on")
                    objectName: "canvas.screen.here.share"
                    Accessible.id: objectName
                    onClicked: Models.ScreenSharing.allow(true)
                }
            }
        }
    }
    Component {
        id: pageView

        CanvasPage {
            sessionId: root.sessionId
            session: root.session
            address: root.readyCount >= 0 && root.current ? Models.Canvas.pageAddress(root.sessionId, root.current.key) : ""
            askTitle: root.askTitle
            onAsked: words => root.askAbout(root.currentKey, words)
        }
    }
    Component {
        id: pictureView

        Item {
            Image {
                id: picture

                /// Empty while the next version loads. The picture on screen stays until then.
                readonly property string address: root.readyCount >= 0 && root.current ? Models.Canvas.pictureAddress(root.sessionId, root.current.key) : ""

                onAddressChanged: if (picture.address.length > 0) picture.source = picture.address
                anchors.centerIn: parent
                width: Math.min(implicitWidth, parent.width)
                height: Math.min(implicitHeight, parent.height)
                sourceSize: Qt.size(Math.round(Screen.width * Screen.devicePixelRatio), Math.round(Screen.height * Screen.devicePixelRatio))
                fillMode: Image.PreserveAspectFit
                cache: false
                smooth: true
                Accessible.role: Accessible.Graphic
                Accessible.name: root.current ? root.current.title : ""
            }
        }
    }
    Component {
        id: fileView

        CanvasFile {
            sessionId: root.sessionId
            item: root.current.item
            local: root.local
        }
    }
    Component {
        id: missingView

        Item {
            EmptyState {
                anchors.centerIn: parent
                width: Math.min(340, parent.width - 32)
                title: qsTr("The file is missing")
                message: root.current ? root.current.key : ""
            }
        }
    }
    Component {
        id: failureView

        Item {
            EmptyState {
                anchors.centerIn: parent
                width: Math.min(340, parent.width - 32)
                title: qsTr("This did not load")
                message: root.failure

                KButton { text: qsTr("Try again"); onClicked: root.load() }
            }
        }
    }
    Component {
        id: loadingView

        Item {
            Spinner { anchors.centerIn: parent; size: 18 }
        }
    }
}
