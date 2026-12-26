import Kodosi 1.0
import QtQuick
import QtWebChannel
import Kodosi.Models 1.0 as Models

/// The page of Notes, and what the app does for it.
EditorWebView {
    id: root

    property bool up: false
    property bool attached: false
    final property bool ready: false
    final property double notebook: 0
    /// The person has the page before them, and its notebook is still the open one.
    readonly property bool current: up && ready && notebook === Models.Notes.notebook

    hostScript: `
        new QWebChannel(qt.webChannelTransport, ({ objects: { page } }) => {
          let picked;
          let imported;
          const host = window.notesView.hosted(
            {
              theme: page.look, language: page.language, scale: page.scale,
              ready: () => page.ready(), copy: (text) => page.copy(text),
              openChat: (session, draft) => new Promise((resolve) => page.openChat(session ?? "", draft?.text ?? "", draft?.ink ?? "", resolve)),
              newSession: () => page.newSession(),
              pickFile: (most) => new Promise((resolve) => { picked = resolve; page.pick(false, most); }),
              importMarkdown: (most) => new Promise((resolve) => { imported = resolve; page.pick(true, most); }),
              saveFile: (file) => page.save(file.name, file.data),
              showFile: (path) => new Promise((resolve) => page.show(path, resolve)),
              openUrl: (url) => page.open(url),
            },
            (frame) => page.sent(frame),
          );
          page.picked.connect((files) => { picked?.(JSON.parse(files)); picked = undefined; });
          page.imported.connect((notes) => { imported?.(JSON.parse(notes)); imported = undefined; });
          page.received.connect(host.deliver);
          page.raised.connect(host.show);
          page.lowered.connect(host.hide);
          page.reopened.connect(host.reopen);
          page.lookChanged.connect(() => host.restyle(page.look));
          page.scaleChanged.connect(() => host.rescale(page.scale));
          page.started();
        });`

    entryPoint: "kodosi-notes://view/index.html"

    /// Shows Dosi's conversation. Words that come along begin a message there, and nothing is sent.
    function openDosi(words: string, ink: string): bool {
        if (words.length === 0) {
            Models.Dosi.openConversation();
            return true;
        }
        if (!Models.Dosi.status.takesMessages || (ink.length > 0 && !Models.Dosi.attachments.addInk(ink)))
            return false;
        Models.Dosi.ask(words);
        return true;
    }
    /// The same for the chat of a session. Nothing moves unless it shows a chat that has room for the picture.
    function openSession(id: string, words: string, ink: string): bool {
        const session = Identity.session(id);
        if (!session || (words.length > 0 && !(session.face && session.shownFace === "chat")))
            return false;
        const chat = Models.Chats.chat(id);
        if (ink.length > 0 && !chat.attachments.canAddInk(ink))
            return false;
        const shown = session.projectId ? Models.SessionOpener.activateInProject(id, session.projectId) : Models.SessionOpener.activate(id);
        if (!shown || (ink.length > 0 && !chat.attachments.addInk(ink)))
            return false;
        if (words.length > 0)
            chat.begin(words);
        return true;
    }

    Component.onCompleted: root.notebook = Models.Notes.notebook
    onUpChanged: {
        if (!root.attached)
            return;
        if (root.up)
            bridge.raised();
        else
            bridge.lowered();
    }
    onRendererLost: {
        root.attached = false;
        root.ready = false;
    }

    pageBridge: QtObject {
        id: bridge

        readonly property string language: Models.DesktopSettings.currentLanguage
        readonly property real scale: KodosiTheme.textScale
        readonly property var look: KodosiTheme.viewLook

        signal received(string frame)
        signal raised()
        signal lowered()
        signal reopened()
        signal picked(string files)
        signal imported(string notes)

        function sent(frame: string): void {
            Models.Notes.send(root.notebook, frame);
        }
        function ready(): void {
            root.ready = true;
        }
        function copy(text: string): void {
            Models.DesktopFiles.copyText(text);
        }
        /// Without a session it is Dosi's chat.
        function openChat(session: string, words: string, ink: string): bool {
            const opened = root.current && (session.length > 0 ? root.openSession(session, words, ink) : root.openDosi(words, ink));
            if (opened)
                Models.Windows.bringToFront();
            return opened;
        }
        function newSession(): void {
            if (!root.current)
                return;
            Models.Windows.bringToFront();
            if (!Models.Windows.modalOpen)
                Ask.launcher("");
        }
        function pick(markdown: bool, most: int): void {
            if (Models.DesktopFiles.requestNoteFiles(markdown, most))
                return;
            if (markdown)
                bridge.imported("[]");
            else
                bridge.picked("[]");
        }
        function save(name: string, data: string): void {
            Models.DesktopFiles.saveEncodedCopy(name, data);
        }
        function show(path: string): bool {
            if (!Models.DesktopFiles.isHere(path))
                return false;
            Models.DesktopFiles.showInFolder(path);
            return true;
        }
        function open(url: string): void {
            if (/^https?:\/\//i.test(url))
                Qt.openUrlExternally(url);
        }
        function started(): void {
            root.attached = true;
            if (root.up)
                bridge.raised();
        }

        WebChannel.id: "page"
    }
    Connections {
        function onReceived(frame: string) {
            bridge.received(frame);
        }
        function onLost() {
            if (root.attached && root.up)
                bridge.reopened();
        }
        function onFilesRead(markdown: bool, files: string) {
            if (markdown)
                bridge.imported(files);
            else
                bridge.picked(files);
        }

        target: Models.Notes
    }
    Spinner {
        anchors.centerIn: parent
        size: 18
        visible: !root.ready
    }
}
