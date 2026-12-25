pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

/// The tasks of a project: those that nobody took, those under way and those that are done.
Item {
    id: root

    readonly property var presentation: Models.Projects.presentation
    readonly property var content: Models.Projects.content
    readonly property var repositories: content.repositories || []
    readonly property string shownRepository: repositories.some(repository => repository.id === presentation.taskFilter) ? presentation.taskFilter : ""
    readonly property var tasks: (content.tasks || []).filter(task => shownRepository.length === 0 || task.repositoryIds.indexOf(shownRepository) >= 0)

    function change(task: var, action: string, note: string): void {
        let value = { type: "updateTask", taskId: task.id, change: action };
        if (note && note.trim().length)
            value.note = note;
        Models.Projects.act(value);
    }

    component Lane: ColumnLayout {
        id: lane

        required property string title
        required property var values
        property bool folds: false
        readonly property bool open: !folds || !!root.presentation.completed

        Layout.fillWidth: true
        Layout.topMargin: 10
        visible: cards.count > 0
        spacing: 8

        Models.KeyedList {
            id: cards
            values: lane.values
        }
        KKey {
            Layout.leftMargin: 4
            enabled: lane.folds
            Accessible.name: lane.title
            contentItem: RowLayout {
                spacing: 6
                FoldTriangle {
                    visible: lane.folds
                    size: KodosiTheme.scaled(11)
                    open: lane.open
                }
                Footnote { text: lane.title; font.weight: Font.DemiBold }
                RollingText { text: String(cards.count); color: KodosiTheme.inkFaint; font.pixelSize: KodosiTheme.fontFootnote }
            }
            onClicked: Models.Projects.setPresentation("completed", !root.presentation.completed)
        }
        Repeater {
            model: lane.open ? cards : null

            ProjectTaskCard {
                id: card
                repositories: root.repositories
                page: scroll
                onChanged: (action, note) => root.change(card.modelData, action, note)
            }
        }
    }

    KScrollView {
        id: scroll
        anchors.fill: parent
        contentWidth: availableWidth

        ColumnLayout {
            x: 14
            width: Math.min(760, scroll.availableWidth - 28)
            spacing: 8

            ProjectTaskBox {
                repositories: root.repositories
                shownRepository: root.shownRepository
                page: scroll
            }
            EmptyState {
                Layout.fillWidth: true
                Layout.topMargin: 60
                visible: root.tasks.length === 0
                title: qsTr("No tasks yet")
                message: qsTr("Write one above. People and agents can pick it up.")
                art: IconTile { iconName: "tasks"; tint: KodosiTheme.tileTeal; size: 48 }
            }
            Lane {
                title: qsTr("Up for grabs")
                values: root.tasks.filter(task => !task.closed && !task.assignedTo)
            }
            Lane {
                title: qsTr("In progress")
                values: root.tasks.filter(task => !task.closed && !!task.assignedTo)
            }
            Lane {
                title: qsTr("Done")
                folds: true
                values: root.tasks.filter(task => task.closed)
            }
            Item { Layout.preferredHeight: 20 }
        }
    }
}
