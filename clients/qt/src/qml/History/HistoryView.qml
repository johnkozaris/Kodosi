import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The earlier conversations of the agents: pick one, read it, and go on with it in a new session.
KSheet {
    id: root

    readonly property var history: Models.ConversationHistory
    readonly property bool hasList: history.conversations.length > 0
    readonly property bool canSearchEarlier: !hasList && history.hasMore
    readonly property string selectedId: history.selectedConversation.nativeConversationId || ""
    /// Why the conversation did not go on.
    property string failure: ""

    signal resumed

    function openModal(): void {
        Models.ConversationHistory.open(Models.ConversationHistory.provider, "");
        open();
    }

    height: Math.min(640, parent ? parent.height - 32 : 640)
    padding: 0
    widest: 940

    onSelectedIdChanged: failure = ""
    onClosed: {
        Models.DesktopFiles.cancelDirectory("history");
        Models.ConversationHistory.reset();
    }

    Connections {
        function onDirectoryPicked(purpose: string, path: string) {
            if (purpose !== "history" || !root.opened)
                return;
            Models.ConversationHistory.open(Models.ConversationHistory.provider, path);
        }

        target: Models.DesktopFiles
    }
    Connections {
        function onResumed(failure: string) {
            root.failure = failure;
            if (failure.length > 0 || !root.opened)
                return;
            root.close();
            root.resumed();
        }

        target: Models.SessionActions
    }
    contentItem: ColumnLayout {
        spacing: 0

        SheetHead {
            title: qsTr("Resume a conversation")
            onCloseRequested: root.close()

            SegmentedPill {
                compact: true
                options: AgentOptions.historyProviders
                currentValue: root.history.provider
                onActivated: value => Models.ConversationHistory.open(value, root.history.directory)
            }
            KButton {
                compact: true
                iconName: "folder"
                text: root.history.directory.length > 0 ? Models.Sessions.folderName(root.history.directory) : qsTr("All folders")

                onClicked: Models.DesktopFiles.requestDirectory("history", root.history.directory)
            }
            KIconButton {
                Accessible.name: qsTr("All folders")
                glyph: "close"
                size: 24
                visible: root.history.directory.length > 0
                onClicked: Models.ConversationHistory.open(root.history.provider, "")
            }
        }
        RowLayout {
            Layout.fillHeight: true
            Layout.fillWidth: true
            spacing: 0

            Well {
                Layout.fillHeight: true
                Layout.preferredWidth: 290
                Layout.leftMargin: 14
                visible: root.hasList || (root.history.busy && !root.canSearchEarlier)
                radius: KodosiTheme.radiusXl

                HistoryList {
                    anchors.fill: parent
                    anchors.margins: 8
                }
            }
            Item {
                Layout.fillHeight: true
                Layout.fillWidth: true

                EmptyState {
                    anchors.centerIn: parent
                    width: Math.min(360, parent.width - 40)
                    visible: root.selectedId.length === 0 && !root.canSearchEarlier
                    title: root.hasList || root.history.busy ? qsTr("Pick a conversation") : qsTr("Nothing saved here")
                    message: root.hasList || root.history.busy ? qsTr("You see it here before you resume it.") : qsTr("Choose another folder, or switch the agent.")
                    art: AgentMark { program: root.history.provider; size: 52; asleep: true }
                }
                ColumnLayout {
                    anchors.centerIn: parent
                    visible: root.canSearchEarlier
                    spacing: 18
                    AgentMark { Layout.alignment: Qt.AlignHCenter; program: root.history.provider; size: 52; asleep: true }
                    KButton {
                        text: qsTr("Look for older conversations")
                        enabled: !root.history.busy
                        working: root.history.busy
                        onClicked: Models.ConversationHistory.loadMore()
                    }
                }
                HistoryPreview {
                    anchors.fill: parent
                    anchors.margins: 20
                    visible: root.selectedId.length > 0
                }
            }
        }
        Footnote {
            Layout.leftMargin: 22
            Layout.rightMargin: 22
            Layout.topMargin: 8
            color: KodosiTheme.danger
            text: root.failure || root.history.error
            visible: text.length > 0
            wraps: true
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 64
            Layout.leftMargin: 16
            Layout.rightMargin: 16
            spacing: 4

            KIconButton {
                Accessible.name: qsTr("Earlier")
                glyph: "arrow-up"
                size: 26
                visible: root.selectedId.length > 0
                enabled: !root.history.busy && root.history.hasOlder
                onClicked: Models.ConversationHistory.loadOlder()
            }
            KIconButton {
                Accessible.name: qsTr("Later")
                glyph: "arrow-down"
                size: 26
                visible: root.selectedId.length > 0
                enabled: !root.history.busy && root.history.hasNewer
                onClicked: Models.ConversationHistory.loadNewer()
            }
            KButton {
                compact: true
                variant: KButton.Ghost
                visible: root.selectedId.length > 0 && root.history.hasNewer
                enabled: !root.history.busy
                text: qsTr("Latest")
                onClicked: Models.ConversationHistory.loadLatest()
            }
            Item { Layout.fillWidth: true }
            KButton {
                variant: KButton.Primary
                large: true
                iconName: "play"
                working: Models.SessionActions.starting
                enabled: !root.history.busy && !working && root.selectedId.length > 0
                text: qsTr("Resume in a new session")

                onClicked: {
                    root.failure = "";
                    Models.SessionActions.resume(root.history.provider, root.history.selectedConversation);
                }
            }
        }
    }
}
