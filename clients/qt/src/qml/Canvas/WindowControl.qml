pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    required property string sessionId
    required property var session
    readonly property var control: Models.Canvas.desktopWindows[sessionId] || ({})
    readonly property bool remote: session.kind === "remote" || !!control.computer
    readonly property bool presenting: session.isOwner === true && !!control.run
    readonly property bool watchable: presenting && remote && control.watchable === true
        && ["agent", "human", "paused", "pausing", "live"].includes(control.phase)
    readonly property string run: control.run || ""

    implicitHeight: presenting ? strip.implicitHeight + 8 : 0
    onWatchableChanged: if (!watchable) (watch.item as KDialog)?.close()
    onRunChanged: (watch.item as KDialog)?.close()
    onSessionIdChanged: (watch.item as KDialog)?.close()

    function send(action: string): void {
        const request = { "do": action, run: run };
        if (action !== "stop")
            request.generation = control.generation;
        Models.Canvas.desktopIntent(sessionId, request);
    }

    component Actions: RowLayout {
        id: actions

        property bool expanded: false
        readonly property bool person: root.control.phase === "human" || root.control.phase === "live"
        spacing: 6

        KIcon { visible: actions.person; name: "person" }
        AgentMark {
            visible: !actions.person && !root.session.dosi
            program: root.session.program || ""
            session: root.session
            size: 18
        }
        DosiFace {
            visible: !actions.person && !!root.session.dosi
            size: 18
            mood: "resting"
            still: true
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 1
            PlainLabel {
                Layout.fillWidth: true
                text: [root.control.computer?.name, root.control.window || root.session.name].filter(Boolean).join(" · ")
                elide: Text.ElideMiddle
            }
            Caption {
                text: root.control.words || (root.session.dosi ? "Dosi" : Models.Agents.label(root.session.program || ""))
                color: KodosiTheme.inkMuted
                wraps: true
                maximumLineCount: 2
            }
        }
        KButton {
            visible: root.watchable && !actions.expanded && root.control.phase !== "pausing"
            text: qsTr("Watch")
            compact: true
            onClicked: (watch.made() as KDialog).open()
        }
        KButton {
            visible: root.control.canResume === true
            compact: true
            variant: KButton.Primary
            text: qsTr("Resume")
            onClicked: root.send("resume")
        }
        KIconButton {
            Accessible.name: qsTr("Stop control")
            glyph: "stop"
            destructive: true
            size: 26
            onClicked: root.send("stop")
        }
    }
    ColumnLayout {
        id: strip
        visible: root.presenting
        anchors.fill: parent
        anchors.leftMargin: 10
        anchors.rightMargin: 6
        spacing: 4
        Actions { Layout.fillWidth: true }
        Caption {
            visible: !!root.control.watching?.length
            Layout.fillWidth: true
            text: (root.control.watching || []).join(", ")
            color: KodosiTheme.inkMuted
        }
    }
    Later {
        id: watch
        sourceComponent: KDialog {
            id: watching

            width: parent ? Math.min(1120, parent.width - 32) : 800
            height: parent ? Math.min(820, parent.height - 32) : 600
            standardButtons: Dialog.Close
            contentItem: ColumnLayout {
                Actions { Layout.fillWidth: true; expanded: true }
                Loader {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    active: watching.visible && root.watchable
                    sourceComponent: CanvasScreen {
                        sessionId: root.sessionId
                        computer: root.control.computer?.name || root.session.hostLabel || ""
                        shared: root.watchable
                        offline: !root.session.canControl
                        controlled: root.control
                        session: root.session
                    }
                }
            }
        }
    }
}
