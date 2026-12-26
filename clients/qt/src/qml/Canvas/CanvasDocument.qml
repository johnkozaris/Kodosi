import Kodosi 1.0
import QtQuick
import QtWebChannel
import QtWebEngine
import Kodosi.Models 1.0 as Models

EditorWebView {
    id: root

    required property string sessionId
    required property string key
    required property string view
    property string pipe: ""
    property bool shown: false

    hostScript: `
        new QWebChannel(qt.webChannelTransport, ({ objects: { page, app } }) => {
          const host = window.documentHost = window.documentView.hosted(
            { kind: page.view, theme: page.look, preferences: page.preferences, language: page.language, ready: () => page.ready() },
            (frame) => page.sent(frame),
          );
          page.received.connect(host.deliver);
          page.attached.connect(host.attach);
          page.detached.connect(host.detach);
          page.lookChanged.connect(() => host.restyle(page.look));
          page.preferencesChanged.connect(() => host.prefer(page.preferences));
          app.finishing.connect(() => host.leave().then(() => app.finished()));
          page.started();
        });`

    // What is being typed counts once its page is left.
    function leave(): void {
        runJavaScript("window.documentHost?.leave()", WebEngineScript.MainWorld);
    }
    function selection(done: var): void {
        runJavaScript("window.documentHost ? window.documentHost.selection() : ''", WebEngineScript.MainWorld,
            words => done(typeof words === "string" ? words : ""));
    }

    entryPoint: "kodosi-document://view/index.html"
    backgroundColor: KodosiTheme.surface
    onLinkRequested: target => Models.Canvas.followPage(root.sessionId, target)

    Component.onDestruction: Models.Pipes.close(root.pipe)
    onRendererLost: {
        root.shown = false;
        Models.Pipes.close(root.pipe);
        root.pipe = "";
    }

    pageBridge: QtObject {
        id: bridge

        readonly property string view: root.view
        readonly property string language: Models.DesktopSettings.currentLanguage
        readonly property var preferences: {
            const viewers = Models.DesktopSettings.viewers;
            return ({ docx: { pages: viewers.documentPages, dark: viewers.darkDocuments }, xlsx: { dark: viewers.darkSheets },
                pdf: { dark: viewers.darkPdfs } })[root.view] || {};
        }
        readonly property var look: KodosiTheme.viewLook

        signal received(string frame)
        signal attached()
        signal detached()

        function sent(frame: string): void {
            Models.Pipes.send(root.pipe, frame);
        }
        function ready(): void {
            root.shown = true;
        }
        function started(): void {
            root.pipe = Models.Pipes.open(root.sessionId, root.key);
        }

        WebChannel.id: "page"
    }
    Connections {
        function onOpened(pipe: string) {
            if (pipe === root.pipe)
                bridge.attached();
        }
        function onReceived(pipe: string, frame: string) {
            if (pipe === root.pipe)
                bridge.received(frame);
        }
        function onLost(pipe: string) {
            if (pipe === root.pipe)
                bridge.detached();
        }
        function onClosed(pipe: string) {
            if (pipe === root.pipe) {
                root.pipe = "";
                bridge.detached();
            }
        }

        target: Models.Pipes
    }
    Spinner {
        anchors.centerIn: parent
        size: 18
        visible: !root.shown
    }
}
