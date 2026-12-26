import Kodosi 1.0
import QtQuick
import QtWebChannel
import Kodosi.Models 1.0 as Models

/// The page on which people draw on a thing of a canvas.
EditorWebView {
    id: root

    required property string sessionId
    required property string key
    /// The run of the session that a question goes to.
    required property string run
    /// Where it lies. Without a place it is out of sight, and stays only for a stroke that nobody heard yet.
    property CanvasMarks place: null
    readonly property bool over: !place && !pipe.held
    /// The person opened it, not somebody who draws.
    property bool asked: false
    property bool ready: false
    /// It gets the keyboard once it is seen.
    property bool takesKeys: false
    readonly property bool typedIn: ready && takesKeys && !!place
    /// What the person wrote here and did not send. The page has what is typed there already.
    readonly property Models.UnsentWords words: Models.Canvas.unsentWords(sessionId, key)
    readonly property string unsent: words.text
    property string typed: ""

    /// Puts it away. The page says when it is done.
    function dismiss(): void {
        if (pipe.held)
            bridge.dismissed();
        else
            place.putAway(-1, false);
    }

    hostScript: `
        new QWebChannel(qt.webChannelTransport, ({ objects: { page, app } }) => {
          // Until this lies over the canvas, nothing below it moves.
          let cover;
          const covered = new Promise((resolve) => { cover = resolve; });
          // The app answers later, with the number of the question.
          const waiting = [];
          const answer = (ask) => new Promise((resolve) => ask(waiting.push(resolve) - 1));
          page.answered.connect((question, answer) => { waiting[question](answer); delete waiting[question]; });
          const host = window.marksView.hosted(
            {
              theme: app.look, language: app.language, scale: app.scale,
              title: page.title, agent: page.agent, marked: page.marked, asked: page.asked,
              see: () => answer((question) => page.see(question)),
              part: (line) => covered.then(() => answer((question) => page.part(question, line))),
              ask: (words) => answer((question) => page.ask(question, words)),
              ready: async () => { ${shows} page.ready(cover); },
              typed: (words) => page.typed(words),
              close: (line, drawn, waits) => page.close(line ?? -1, drawn, waits),
            },
            (frame) => page.sent(new TextEncoder().encode(frame).toBase64()),
          );
          page.received.connect((frame) => host.deliver(new TextDecoder().decode(Uint8Array.fromBase64(frame))));
          page.attached.connect(host.attach);
          page.written.connect(host.write);
          page.shown.connect(host.show);
          page.dismissed.connect(host.dismiss);
          app.lookChanged.connect(() => host.restyle(app.look));
          app.scaleChanged.connect(() => host.rescale(app.scale));
          app.finishing.connect(() => app.finished());
          host.show();
          page.started();
        });`

    entryPoint: "kodosi-notes://view/index.html"
    backgroundColor: KodosiTheme.sheet
    parent: place ?? DocumentViews.parking
    y: place?.offset ?? 0
    width: parent.width
    height: parent.height - y
    enabled: ready
    opacity: ready ? 1 : 0

    onOverChanged: if (over) destroy()
    onPlaceChanged: {
        if (place)
            bridge.shown();
        else
            bridge.dismissed();
    }
    onTypedInChanged: if (typedIn) forceActiveFocus()
    onUnsentChanged: if (unsent !== typed) bridge.written(unsent)
    onRendererLost: {
        root.ready = false;
        pipe.close();
    }

    pageBridge: QtObject {
        id: bridge

        readonly property string title: root.place?.thing.title ?? ""
        readonly property string agent: root.place?.thing.agent ?? ""
        readonly property bool marked: !!root.place?.drawn
        readonly property bool asked: root.asked

        signal answered(int question, var answer)
        signal received(string frame)
        signal attached()
        signal written(string words)
        signal shown()
        signal dismissed()

        function see(question: int): void {
            root.place?.see(seen => bridge.answered(question, seen));
        }
        function part(question: int, line: real): void {
            // Only a page has more than one view.
            const scrolls = root.place?.thing.view as CanvasPage;
            if (scrolls)
                scrolls.part(line, picture => bridge.answered(question, picture));
            else
                bridge.answered(question, null);
        }
        function ask(question: int, words: var): void {
            Models.Canvas.mark(root.sessionId, root.run, root.key, words, arrived => {
                bridge.answered(question, arrived);
                if (arrived)
                    root.place?.thing.sent();
            });
        }
        function ready(): void {
            root.ready = true;
        }
        function typed(words: string): void {
            root.typed = words;
            root.words.text = words;
        }
        function close(line: real, drawn: bool, waits: bool): void {
            if (root.place)
                root.place.putAway(line, drawn);
            else if (!waits)
                pipe.close();
        }
        function sent(frame: string): void {
            pipe.send(frame);
        }
        function started(): void {
            if (root.unsent.length > 0)
                bridge.written(root.unsent);
            pipe.open();
        }

        WebChannel.id: "page"
    }
    PagePipe {
        id: pipe

        sessionId: root.sessionId
        key: "sheet:" + root.key
        onAttached: bridge.attached()
        onReceived: frame => bridge.received(frame)
    }
}
