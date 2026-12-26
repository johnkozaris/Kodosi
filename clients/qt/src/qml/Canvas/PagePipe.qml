import QtQuick
import Kodosi.Models 1.0 as Models

/// The pipe between a page and a thing of a session. It comes back by itself when it breaks, and ends with the session.
QtObject {
    id: root

    required property string sessionId
    required property string key
    property string pipe: ""
    readonly property bool held: pipe.length > 0
    readonly property Connections news: Connections {
        function onOpened(pipe: string): void {
            if (pipe === root.pipe)
                root.attached();
        }
        function onReceived(pipe: string, frame: string): void {
            if (pipe === root.pipe)
                root.received(frame);
        }
        function onLost(pipe: string): void {
            if (pipe === root.pipe)
                root.detached();
        }
        function onClosed(pipe: string): void {
            if (pipe !== root.pipe)
                return;
            root.pipe = "";
            root.detached();
        }

        target: Models.Pipes
    }

    signal attached()
    signal detached()
    signal received(string frame)

    function open(): void {
        pipe = Models.Pipes.open(sessionId, key);
    }
    function send(frame: string): void {
        Models.Pipes.send(pipe, frame);
    }
    function close(): void {
        Models.Pipes.close(pipe);
        pipe = "";
    }

    Component.onDestruction: close()
}
