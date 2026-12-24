import QtQuick

/// What someone does with the words of a field, on a right click.
KMenu {
    id: root

    /// A field or a text area.
    required property var field
    /// What takes the files and pictures that someone pastes, or nothing.
    property var attachments: null

    KMenuItem {
        text: qsTr("Cut")
        enabled: root.field.selectedText.length > 0 && !root.field.readOnly
        onTriggered: root.field.cut()
    }
    KMenuItem {
        text: qsTr("Copy")
        enabled: root.field.selectedText.length > 0
        onTriggered: root.field.copy()
    }
    KMenuItem {
        text: qsTr("Paste")
        enabled: !root.field.readOnly
        onTriggered: {
            if (!root.attachments?.paste())
                root.field.paste();
        }
    }
    KMenuSeparator {}
    KMenuItem {
        text: qsTr("Select all")
        enabled: root.field.length > 0
        onTriggered: root.field.selectAll()
    }
}
