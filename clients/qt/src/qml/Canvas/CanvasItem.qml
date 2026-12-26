pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// One thing on a canvas: the browser, the screen or a file. Another thing gets an item of its own.
Item {
    id: root

    required property string sessionId
    required property var session
    required property var canvas
    required property string key
    required property string askTitle
    /// Who is asked.
    required property string agent
    readonly property bool local: session.kind === "local"
    readonly property bool hostOffline: session.away === true
    readonly property bool screenShared: canvas?.screen?.shared === true
    /// What the canvas says about the file now, or null for the browser and the screen.
    readonly property var file: (canvas?.items ?? []).find(item => item.key === key) ?? null
    readonly property string title: file?.name ?? qsTr("Browser")
    readonly property var viewers: ({ docx: "documents", xlsx: "sheets", pptx: "presentations", pdf: "pdfs", text: "texts" })
    readonly property string documentView: file && file.missing !== true && Models.CanvasWeb.available
        && Models.DesktopSettings.viewers[viewers[file.view]] === true ? file.view : ""
    /// The version to read here. A document reads itself.
    readonly property string wanted: file && file.missing !== true && documentView.length === 0 ? String(file.revision) : ""
    property bool loaded: false
    /// What it shows had to come first.
    property bool came: false
    /// Qt cannot read its picture.
    property bool unreadable: false
    property int round: 0
    property string failure: ""
    property CanvasDocument document: null
    /// What shows it now.
    readonly property var view: document ?? body.item
    /// The page that it shows, as a live document or as it is.
    readonly property var page: document ?? (body.item as CanvasPage)
    /// People can draw on it, and ask about that.
    readonly property bool takesMarks: visible && session.canAsk === true && Models.CanvasWeb.available
        && (key === "browser" ? canvas?.browser?.state === "awake"
            : !!page || file?.kind === "picture" && file.missing !== true && !FileKinds.isPage(file) && !unreadable)
    property alias marks: sheet

    signal asked(string words)
    /// A question about the marks went out.
    signal sent()

    function load(): void {
        failure = "";
        if (wanted.length > 0 && Models.CanvasFiles.load(sessionId, key))
            show();
    }
    function show(): void {
        // The next version waits below the marks.
        if (sheet.open)
            return;
        loaded = true;
        ++round;
    }
    /// The words that someone selected in it.
    function selection(done: var): void {
        if (page)
            page.selection(done);
        else
            done("");
    }

    onWantedChanged: load()

    Connections {
        function onLoaded(sessionId: string, key: string) {
            if (sessionId !== root.sessionId || key !== root.key)
                return;
            root.came = true;
            root.show();
        }
        function onFailed(sessionId: string, key: string, message: string) {
            if (sessionId !== root.sessionId || key !== root.key)
                return;
            root.loaded = false;
            root.failure = message;
        }

        target: Models.CanvasFiles
    }
    Loader {
        id: body

        anchors.fill: parent
        sourceComponent: root.key === "browser" ? browserView
            : root.key === "screen" ? (root.local ? hereScreenView : screenView)
            : !root.file ? null
            : root.file.missing === true ? missingView
            : root.documentView.length > 0 ? (root.visible ? documentPlace : null)
            : !root.loaded ? (root.failure.length > 0 ? failureView : loadingView)
            : root.file.kind === "picture" && !FileKinds.isPage(root.file) ? pictureView
            : FileKinds.isDocument(root.file.kind) || !Models.CanvasWeb.available ? fileView
            : pageView
    }
    CanvasMarks {
        id: sheet

        anchors.fill: parent
        thing: root
        onOpenChanged: if (!open) root.load()
    }
    Component {
        id: browserView

        CanvasBrowser {
            local: root.local
            sessionId: root.sessionId
            browser: root.canvas.browser
            computer: root.session.hostLabel || ""
            offline: root.hostOffline
            askTitle: root.askTitle
            onAsking: words => root.asked(words)
            onMarking: Qt.callLater(sheet.press)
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
                art: IconWell { iconName: "display" }

                KButton {
                    visible: !root.screenShared
                    text: qsTr("Turn on")
                    onClicked: Models.ScreenSharing.allow(true)
                }
            }
        }
    }
    Component {
        id: documentPlace

        // The document lives on without a place for a while, and only one place holds it.
        Item {
            id: place

            Component.onCompleted: root.document = DocumentViews.show(root.sessionId, root.key, root.documentView, place)
            Component.onDestruction: {
                root.document = null;
                DocumentViews.hide(root.sessionId, root.key, place);
            }
        }
    }
    Component {
        id: pageView

        CanvasPage {
            sessionId: root.sessionId
            session: root.session
            address: root.round > 0 ? Models.CanvasFiles.pageAddress(root.sessionId, root.key) : ""
            askTitle: root.askTitle
            onAsked: words => root.asked(words)
        }
    }
    Component {
        id: pictureView

        Item {
            Image {
                id: picture

                /// Empty while the next version loads. The picture on screen stays until then.
                readonly property string address: root.round > 0 ? Models.CanvasFiles.pictureAddress(root.sessionId, root.key) : ""

                onAddressChanged: if (address.length > 0) source = address
                onStatusChanged: root.unreadable = status === Image.Error
                anchors.fill: parent
                sourceSize: Qt.size(Math.round(Screen.width * Screen.devicePixelRatio), Math.round(Screen.height * Screen.devicePixelRatio))
                fillMode: Image.PreserveAspectFit
                // The window goes on while Qt reads a picture that came. One that is here already takes the place of the last thing without a gap.
                asynchronous: root.came
                retainWhileLoading: true
                cache: false
                smooth: true
                Accessible.role: Accessible.Graphic
                Accessible.name: root.file ? root.file.name : ""
            }
            Spinner {
                anchors.centerIn: parent
                size: 18
                visible: picture.status === Image.Loading && picture.implicitWidth === 0
            }
            Loader {
                anchors.fill: parent
                active: root.unreadable
                sourceComponent: fileView
            }
        }
    }
    Component {
        id: fileView

        CanvasFile {
            sessionId: root.sessionId
            item: root.file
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
                message: root.key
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
