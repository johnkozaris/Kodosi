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
    property bool shown: false
    /// How high the bar above the file is.
    property real barHeight: 0

    scripts: [script("typing")]
    hostScript: `
        new QWebChannel(qt.webChannelTransport, ({ objects: { page, teller, app } }) => {
          Object.assign(window, { tellTyping: teller.typing, tellStep: teller.did });
          const host = window.documentHost = window.documentView.hosted(
            { kind: page.view, theme: app.look, preferences: page.preferences, language: app.language, ready: () => page.ready() },
            (frame) => page.sent(frame),
          );
          page.received.connect(host.deliver);
          page.attached.connect(host.attach);
          page.detached.connect(host.detach);
          app.lookChanged.connect(() => host.restyle(app.look));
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
    /// Someone draws on the file. That lies below its bar, and what was typed counts now.
    function hold(): void {
        leave();
        runJavaScript("window.documentHost?.top()", WebEngineScript.MainWorld, height => root.barHeight = height ?? 0);
    }
    /// The file is one view for them, with what was typed last and without a caret.
    function see(done: var): void {
        const settled = "documentHost.leave().then(() => { document.activeElement?.blur(); return [documentHost.top(), innerWidth, innerHeight]; })";
        step(settled, view => {
            if (!view)
                return done();
            const [top, width, height] = [view[0], view[1], view[2] - view[0]];
            still(top, 0, [], picture => done({ width: width, height: height, whole: height }, picture));
        });
    }

    entryPoint: "kodosi-document://view/index.html"
    backgroundColor: KodosiTheme.surface
    onLinkRequested: target => Models.Canvas.followPage(root.sessionId, target)

    onRendererLost: {
        root.shown = false;
        pipe.close();
    }

    pageBridge: QtObject {
        id: bridge

        readonly property string view: root.view
        readonly property var preferences: {
            const viewers = Models.DesktopSettings.viewers;
            return ({ docx: { pages: viewers.documentPages, dark: viewers.darkDocuments }, xlsx: { dark: viewers.darkSheets },
                pdf: { dark: viewers.darkPdfs } })[root.view] || {};
        }

        signal received(string frame)
        signal attached()
        signal detached()

        function sent(frame: string): void {
            pipe.send(frame);
        }
        function ready(): void {
            root.shown = true;
        }
        function started(): void {
            pipe.open();
        }

        WebChannel.id: "page"
    }
    PagePipe {
        id: pipe

        sessionId: root.sessionId
        key: root.key
        onAttached: bridge.attached()
        onDetached: bridge.detached()
        onReceived: frame => bridge.received(frame)
    }
    Spinner {
        anchors.centerIn: parent
        size: 18
        visible: !root.shown
    }
}
