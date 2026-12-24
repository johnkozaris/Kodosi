import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// What someone can do with a project in the sidebar.
KMenu {
    id: root

    property string projectId: ""

    MarkUnreadItem {
        unread: Models.Projects.unreadProjects.indexOf(root.projectId) >= 0
        onMarked: unread => Models.Projects.markUnread(root.projectId, unread)
    }
}
