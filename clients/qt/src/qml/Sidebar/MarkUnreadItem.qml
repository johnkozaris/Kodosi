import Kodosi 1.0
import QtQuick

/// Marks something as read or unread, whichever it is not.
KMenuItem {
    id: root

    required property bool unread

    signal marked(bool unread)

    text: root.unread ? qsTr("Mark as read") : qsTr("Mark as unread")
    iconName: root.unread ? "answered" : "app-badge"
    onTriggered: root.marked(!root.unread)
}
