pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

/// Where the person writes a new task, picks its repositories and the ones whose tasks show.
FocusScope {
    id: root

    required property var repositories
    /// The repository whose tasks the page shows, or none.
    required property string shownRepository
    /// The page around the box, which follows the words that the person writes in it.
    required property KScrollView page
    readonly property var presentation: Models.Projects.presentation
    readonly property var chosen: presentation.taskRepositories || []
    readonly property string issueRepository: presentation.taskIssueRepository || ""
    readonly property bool adding: activeFocus || (presentation.taskDescription || "").length > 0 || chosen.length > 0 || issueRepository.length > 0

    function add(): void {
        const title = (presentation.taskTitle || "").trim();
        if (title.length === 0 || Models.Projects.addingTask)
            return;
        let action = { type: "createTask", title: title, description: (presentation.taskDescription || "").trim(),
            repositoryIds: chosen.filter(id => repositories.some(repository => repository.id === id)) };
        if (repositories.some(repository => repository.id === issueRepository))
            action.issueRepositoryId = issueRepository;
        Models.Projects.submitTask(action);
    }
    function toggle(id: string): void {
        const next = chosen.indexOf(id) >= 0 ? chosen.filter(entry => entry !== id) : chosen.concat([id]);
        Models.Projects.setPresentation("taskRepositories", next);
    }

    Layout.fillWidth: true
    Layout.topMargin: 2
    implicitHeight: fields.implicitHeight

    Raised { anchors.fill: parent; radius: KodosiTheme.radiusXl; elevation: root.adding ? 2 : 1 }
    Rectangle {
        anchors.fill: parent
        radius: KodosiTheme.radiusXl
        color: "transparent"
        border.width: 1.5
        border.color: KodosiTheme.alpha(KodosiTheme.accent, root.adding ? 0.5 : 0)

        Behavior on border.color { ColorAnimation { duration: KodosiTheme.motionFade } }
    }
    ColumnLayout {
        id: fields
        width: parent.width
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 42
            Layout.leftMargin: 14
            Layout.rightMargin: 8
            spacing: 10

            KIcon { size: KodosiTheme.scaled(14); name: "add"; color: root.adding ? KodosiTheme.accentStrong : KodosiTheme.inkFaint }
            LineInput {
                id: quick
                Layout.fillWidth: true
                focus: true
                text: root.presentation.taskTitle || ""
                placeholderText: qsTr("Add a task")
                font.pixelSize: KodosiTheme.fontCallout
                onTextEdited: Models.Projects.setPresentation("taskTitle", text)
                onAccepted: root.add()
            }
            KButton {
                compact: true
                variant: KButton.Ghost
                visible: root.repositories.length > 0
                iconName: "repository"
                text: (root.repositories.find(repository => repository.id === root.shownRepository) || { name: qsTr("All") }).name
                Accessible.name: qsTr("Show tasks for one repository")
                tip: Accessible.name
                onClicked: filterMenu.toggle()

                KeyPopup {
                    id: filterMenu
                    sourceComponent: KMenu {
                        id: filters

                        KMenuItem { text: qsTr("All repositories"); onTriggered: Models.Projects.setPresentation("taskFilter", "") }
                        MenuItems {
                            menu: filters
                            after: 1
                            model: root.repositories

                            KMenuItem {
                                required property var modelData
                                text: modelData.name
                                iconName: "repository"
                                onTriggered: Models.Projects.setPresentation("taskFilter", modelData.id)
                            }
                        }
                    }
                }
            }
            KButton {
                compact: true
                variant: KButton.Primary
                visible: quick.text.trim().length > 0
                working: Models.Projects.addingTask
                text: qsTr("Add")
                onClicked: root.add()
            }
            KIconButton {
                visible: quick.text.trim().length === 0
                size: 28
                glyph: "issue"
                open: issuePopover.opened
                Accessible.name: qsTr("Add issues")
                tip: open ? "" : Accessible.name
                onClicked: issuePopover.toggle()

                KeyPopup {
                    id: issuePopover
                    trailing: true
                    gap: 6
                    sourceComponent: KPopover {
                        width: 420
                        padding: 12
                        contentItem: Loader {
                            active: issuePopover.opened
                            sourceComponent: IssuePicker {}
                        }
                    }
                }
            }
        }
        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 14
            Layout.rightMargin: 14
            Layout.bottomMargin: 12
            visible: root.adding
            spacing: 8

            EditorScrollView {
                Layout.fillWidth: true
                page: root.page
                editor: description

                KTextArea {
                    id: description
                    leftPadding: 0
                    draft: root.presentation.taskDescription || ""
                    onEdited: words => Models.Projects.setPresentation("taskDescription", words)
                    placeholderText: qsTr("Context for whoever picks it up")
                }
            }
            Flow {
                Layout.fillWidth: true
                visible: root.repositories.length > 0
                spacing: 6

                Repeater {
                    model: root.repositories

                    KKey {
                        id: choice

                        required property var modelData
                        readonly property bool on: root.chosen.indexOf(modelData.id) >= 0

                        implicitWidth: tag.implicitWidth
                        implicitHeight: tag.implicitHeight
                        give: 0.95
                        underlined: true
                        Accessible.name: modelData.name
                        Accessible.checkable: true
                        Accessible.checked: on
                        contentItem: Tag {
                            id: tag
                            text: choice.modelData.name
                            iconName: choice.on ? "check" : "repository"
                            tone: choice.on ? Tag.Accent : Tag.Neutral
                        }
                        onClicked: root.toggle(modelData.id)
                    }
                }
                KKey {
                    id: issueChoice

                    readonly property var chosenRepository: root.repositories.find(repository => repository.id === root.issueRepository) || null

                    implicitWidth: issueTag.implicitWidth
                    implicitHeight: issueTag.implicitHeight
                    give: 0.95
                    underlined: true
                    Accessible.name: issueTag.text
                    contentItem: Tag {
                        id: issueTag
                        text: issueChoice.chosenRepository ? qsTr("Issue in %1").arg(issueChoice.chosenRepository.name) : qsTr("Open as an issue")
                        iconName: "issue"
                        tone: issueChoice.chosenRepository ? Tag.Accent : Tag.Neutral
                    }
                    onClicked: issueMenu.toggle()

                    KeyPopup {
                        id: issueMenu
                        sourceComponent: KMenu {
                            id: issues

                            KMenuItem {
                                text: qsTr("No issue")
                                enabled: issueChoice.chosenRepository !== null
                                onTriggered: Models.Projects.setPresentation("taskIssueRepository", "")
                            }
                            MenuItems {
                                menu: issues
                                after: 1
                                model: root.repositories

                                KMenuItem {
                                    required property var modelData
                                    text: modelData.name
                                    iconName: "repository"
                                    onTriggered: Models.Projects.setPresentation("taskIssueRepository", modelData.id)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
