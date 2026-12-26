import Kodosi 1.0
import QtQuick
import QtWebChannel
import QtWebEngine
import Kodosi.Models 1.0 as Models

LocalWebView {
    id: root

    required property string address
    required property string sessionId
    /// The session whose agent, or Dosi, is asked about selected words.
    required property var session
    /// What the key above selected words says. Empty where nobody can be asked.
    property string askTitle: ""
    property point place
    property bool prepared: false
    property string shown: ""
    property bool loaded: false
    /// The selected words and their place in the view, as the page's watcher tells them.
    property string selectedWords: ""
    property rect selectedPlace

    signal asked(string words)

    function selection(done: var): void {
        runJavaScript("getSelection().toString()", WebEngineScript.ApplicationWorld, result => done(String(result || "")));
    }
    function show(): void {
        if (!prepared || address.length === 0 || address === shown)
            return;
        if (shown.length > 0 && !loading)
            place = scrollPosition;
        shown = address;
        loaded = false;
        selectedWords = "";
        url = shown;
    }
    /// For those who draw on it: where the page is, with a picture of the view.
    function see(done: var): void {
        step("kodosiPage.place()", place => {
            if (place)
                still(0, place.top, place.over, picture => done({ width: place.width, height: place.height, whole: place.whole }, picture));
            else
                done();
        });
    }
    /// The view that begins at this line, without what hangs over the page.
    function part(line: real, done: var): void {
        step(`kodosiPage.show(${line})`, top => {
            if (top === null)
                done();
            else
                still(0, top, [], done);
        });
    }
    /// The page is as it was again, at this line.
    function rest(line: real, done: var): void {
        step(line < 0 ? "kodosiPage.rest()" : `kodosiPage.rest(${line})`, done);
    }

    WebEngineProfilePrototype {
        id: privateProfile
    }

    // A page that sets no ground of its own expects white behind its dark words.
    backgroundColor: loaded ? KodosiTheme.pageGround : KodosiTheme.sheet
    settings.pluginsEnabled: true
    settings.pdfViewerEnabled: true
    settings.playbackRequiresUserGesture: true
    // The watcher and its channel live in a world that the page's own scripts cannot reach.
    webChannelWorld: WebEngineScript.ApplicationWorld
    webChannel: WebChannel {
        registeredObjects: [watcher, root.teller]
    }
    userScripts.collection: [{
        name: "channel",
        sourceUrl: "qrc:///qtwebchannel/qwebchannel.js",
        injectionPoint: WebEngineScript.DocumentCreation,
        worldId: WebEngineScript.ApplicationWorld
    }, {
        name: "teller",
        sourceCode: `var tellSelection = () => {}, tellTyping = tellSelection, tellStep = tellSelection;
            new QWebChannel(qt.webChannelTransport, ({ objects: { page, teller } }) => {
              tellSelection = ({ words, rect }) => page.selected(words, rect?.x ?? 0, rect?.y ?? 0, rect?.width ?? 0, rect?.height ?? 0);
              tellTyping = teller.typing;
              tellStep = teller.did;
            });`,
        injectionPoint: WebEngineScript.DocumentReady,
        worldId: WebEngineScript.ApplicationWorld
    }, script("selection"), script("still"), script("typing")]

    Component.onCompleted: {
        const page = privateProfile.instance();
        if (!Models.CanvasWeb.preparePage(page))
            return;
        root.profile = page;
        root.prepared = true;
        root.show();
    }
    onAddressChanged: show()
    onNavigationRequested: request => {
        const target = request.url.toString();
        const page = target.split("#")[0] === root.shown;
        const empty = target === "about:blank" || target === "about:srcdoc";
        if (page || (empty && !request.isMainFrame))
            return;
        request.reject();
        if (request.navigationType === WebEngineNavigationRequest.LinkClickedNavigation && request.userInitiated)
            root.linkRequested(request.url);
    }
    onLinkRequested: target => Models.Canvas.followPage(root.sessionId, target)
    onLoadingChanged: info => {
        if (info.status !== WebEngineLoadingInfo.LoadSucceededStatus || info.url.toString() !== root.shown)
            return;
        root.loaded = true;
        if (root.place.x || root.place.y) {
            runJavaScript("scrollTo(" + root.place.x + ", " + root.place.y + ")", WebEngineScript.ApplicationWorld);
            root.place = Qt.point(0, 0);
        }
    }

    QtObject {
        id: watcher

        function selected(words: string, x: real, y: real, width: real, height: real): void {
            root.selectedWords = words;
            if (words.length > 0)
                root.selectedPlace = Qt.rect(x, y, width, height);
        }

        WebChannel.id: "page"
    }
    KKey {
        readonly property bool offered: root.askTitle.length > 0 && root.selectedWords.length > 0
        readonly property real middle: (root.selectedPlace.x + root.selectedPlace.width / 2) * root.zoomFactor

        x: Math.round(Math.max(8, Math.min(root.width - width - 8, middle - width / 2)))
        y: Math.round(Math.max(3, root.selectedPlace.y * root.zoomFactor - height - 5))
        z: 1
        height: 30
        leftPadding: 6
        rightPadding: 12
        opacity: offered ? 1 : 0
        scale: offered ? 1 : 0.92
        visible: opacity > 0 && root.enabled
        transformOrigin: Item.Bottom
        focusPolicy: Qt.NoFocus
        Accessible.name: root.askTitle
        contentItem: Row {
            spacing: 7

            AgentMark {
                anchors.verticalCenter: parent.verticalCenter
                visible: root.session.dosi !== true
                program: root.session.program || ""
                size: 16
            }
            DosiFace {
                anchors.verticalCenter: parent.verticalCenter
                visible: root.session.dosi === true
                size: 16
                mood: "resting"
                still: true
            }
            Footnote {
                anchors.verticalCenter: parent.verticalCenter
                text: root.askTitle
                color: KodosiTheme.accentStrong
                font.weight: Font.DemiBold
            }
        }
        background: Raised {
            radius: height / 2
            fill: KodosiTheme.lifted
            elevation: 2
        }
        onClicked: {
            root.asked(root.selectedWords);
            root.selectedWords = "";
            root.runJavaScript("getSelection().removeAllRanges()", WebEngineScript.ApplicationWorld);
        }

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionSnappy } }
        Behavior on scale { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
    }
}
