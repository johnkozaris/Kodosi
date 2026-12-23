import QtQuick

/// A list of choices below a key.
LauncherDropdown {
    id: root

    property alias rows: list.rows
    property alias listWidth: list.listWidth

    signal picked(string id)

    onOpened: list.reset()

    contentItem: PickerList {
        id: list

        onPicked: id => root.picked(id)
        onClosed: root.close()
    }
}
