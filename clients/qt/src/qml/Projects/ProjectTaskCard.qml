pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

/// One task of a project. A press on its title shows the whole of it.
Item {
    id: root

    required property var modelData
    required property var repositories
    /// The page around the card, which follows the words that the person writes in it.
    required property KScrollView page
    readonly property var presentation: Models.Projects.presentation
    readonly property bool expanded: presentation.expandedTask === modelData.id
    readonly property string note: root.presentation["note." + modelData.id] ?? modelData.note ?? ""
    readonly property bool edited: note.trim().length > 0 && note.trim() !== (modelData.note || "").trim()
    readonly property bool mine: !!modelData.assignedTo && modelData.assignedTo === Models.Account.userId
    readonly property var terminal: Identity.session(modelData.terminalId || "")
    readonly property var version: modelData.version
    property bool ready: false

    signal changed(action: string, note: string)

    Layout.fillWidth: true
    implicitHeight: column.implicitHeight + 24

    Component.onCompleted: ready = true
    onVersionChanged: {
        if (ready && !KodosiTheme.reduceMotion)
            wash.restart();
    }

    Raised {
        anchors.fill: parent
        radius: KodosiTheme.radiusLg
        fill: hover.hovered && !root.expanded ? KodosiTheme.lifted : KodosiTheme.raised
        elevation: root.expanded ? 2 : 1
    }
    Rectangle {
        id: glow
        anchors.fill: parent
        radius: KodosiTheme.radiusLg
        color: KodosiTheme.glowAmber
        opacity: 0
        visible: opacity > 0
    }
    SequentialAnimation {
        id: wash
        NumberAnimation { target: glow; property: "opacity"; to: 0.3; duration: 180; easing.type: Easing.OutQuad }
        NumberAnimation { target: glow; property: "opacity"; to: 0; duration: 2400; easing.type: Easing.OutQuad }
    }
    Rectangle {
        x: -1
        y: 12
        width: 3
        height: parent.height - 24
        radius: 1.5
        visible: root.mine && !root.modelData.closed
        color: KodosiTheme.accent
    }
    HoverHandler { id: hover }
    ColumnLayout {
        id: column
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: 12
        anchors.leftMargin: 14
        spacing: 12

        RowLayout {
            Layout.fillWidth: true
            spacing: 12

            KKey {
                id: check
                Layout.alignment: Qt.AlignTop
                implicitWidth: 22
                implicitHeight: 22
                radius: width / 2
                give: 0.95
                tip: root.modelData.closed ? qsTr("Reopen") : qsTr("Complete")
                enabled: !Models.Projects.changingTask
                Accessible.name: root.modelData.closed ? qsTr("Reopen %1").arg(root.modelData.title) : qsTr("Complete %1").arg(root.modelData.title)

                contentItem: Item {
                    KIcon {
                        anchors.centerIn: parent
                        size: 22
                        name: root.modelData.closed ? "done" : "circle"
                        solid: root.modelData.closed
                        color: root.modelData.closed ? KodosiTheme.ready : check.hovered ? KodosiTheme.accent : KodosiTheme.inkFaint
                    }
                }
                onClicked: root.changed(root.modelData.closed ? "reopen" : "close", "")
            }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 6

                PlainLabel {
                    text: root.modelData.title
                    color: root.modelData.closed ? KodosiTheme.inkMuted : KodosiTheme.ink
                    font.weight: Font.Medium
                    font.strikeout: root.modelData.closed
                    wraps: true
                    maximumLineCount: root.expanded ? 8 : 2

                    TapHandler { onTapped: Models.Projects.setPresentation("expandedTask", root.expanded ? "" : root.modelData.id) }
                }
                Flow {
                    Layout.fillWidth: true
                    visible: root.modelData.repositoryIds.length > 0 || !!root.modelData.issue || root.terminal !== null
                        || (root.modelData.closed && !!root.modelData.note)
                    spacing: 5

                    Repeater {
                        model: root.repositories.filter(repository => root.modelData.repositoryIds.indexOf(repository.id) >= 0)

                        Tag {
                            required property var modelData

                            text: modelData.name
                            iconName: "repository"
                        }
                    }
                    Tag { visible: !!root.modelData.issue; text: root.modelData.issue ? "#" + root.modelData.issue.number : ""; iconName: "issue" }
                    Tag {
                        visible: root.terminal !== null
                        text: root.terminal ? root.terminal.name : ""
                        iconName: "terminal"
                        tone: root.terminal && root.terminal.working ? Tag.Accent : Tag.Neutral
                    }
                    Tag {
                        visible: root.modelData.closed && !!root.modelData.note
                        text: root.modelData.note || ""
                        iconName: "quote"
                        tone: Tag.Ready
                    }
                }
            }
            PersonAvatar {
                Layout.alignment: Qt.AlignTop
                visible: !!root.modelData.assignedName
                name: root.modelData.assignedName || ""
                key: root.modelData.assignedTo || ""
                isSelf: root.mine
                size: 24
            }
            KButton {
                Layout.alignment: Qt.AlignTop
                compact: true
                variant: KButton.Tinted
                visible: !root.modelData.assignedName && !root.modelData.closed
                opacity: hover.hovered || root.expanded || visualFocus ? 1 : 0
                enabled: !Models.Projects.changingTask
                text: qsTr("Pick up")
                Accessible.name: qsTr("Pick up %1").arg(root.modelData.title)
                onClicked: root.changed("claim", "")
            }
        }
        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 34
            visible: root.expanded
            spacing: 12

            KReadOnlyText {
                Layout.fillWidth: true
                text: root.modelData.description
                color: KodosiTheme.inkMuted
                visible: text.length > 0
            }
            Well {
                Layout.fillWidth: true
                implicitHeight: Math.max(54, noteView.implicitHeight + 4)
                radius: KodosiTheme.radiusMd

                EditorScrollView {
                    id: noteView
                    anchors.fill: parent
                    page: root.page
                    editor: noteInput

                    KTextArea {
                        id: noteInput
                        draft: root.note
                        onEdited: words => Models.Projects.setPresentation("note." + root.modelData.id, words)
                        placeholderText: qsTr("Result or pull request link")
                    }
                }
            }
            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                KButton {
                    compact: true
                    variant: KButton.Ghost
                    visible: !!root.modelData.issue
                    iconName: "open"
                    text: root.modelData.issue ? qsTr("Open issue #%1").arg(root.modelData.issue.number) : ""
                    onClicked: {
                        const url = root.modelData.issue.url;
                        if (/^https?:\/\//.test(url))
                            Qt.openUrlExternally(url);
                    }
                }
                KButton {
                    compact: true
                    variant: KButton.Ghost
                    text: qsTr("Release")
                    visible: !root.modelData.closed && !!root.modelData.assignedTo
                    enabled: !Models.Projects.changingTask
                    onClicked: root.changed("release", "")
                }
                Item { Layout.fillWidth: true }
                KButton {
                    compact: true
                    variant: KButton.Primary
                    text: root.modelData.closed ? qsTr("Save note") : qsTr("Complete")
                    enabled: !Models.Projects.changingTask && (!root.modelData.closed || root.edited)
                    onClicked: root.changed("close", root.edited ? root.note : "")
                }
            }
        }
    }
}
