pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// The project that the session is for.
PickerKey {
    id: root

    required property string project
    readonly property var projects: Models.Projects.projects

    signal picked(string id)

    visible: projects.length > 0 || project.length > 0
    title: project ? projects.find(entry => entry.id === project)?.name || qsTr("Project unavailable") : qsTr("No project")
    Accessible.name: qsTr("Project")
    tip: open ? "" : Accessible.name
    glyph: KIcon { size: KodosiTheme.scaled(14); name: "projects"; color: root.look.inkMuted }
    menu: PickerMenu {
        listWidth: 250
        rows: [{ id: "", title: qsTr("No project"), current: !root.project }]
            .concat(root.projects.map(entry => ({ id: entry.id, title: entry.name, current: entry.id === root.project })))
        onPicked: id => {
            root.picked(id)
            close()
        }
    }
}
