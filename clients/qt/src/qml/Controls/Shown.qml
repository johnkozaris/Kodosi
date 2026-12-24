import QtQuick

/// A part that is made when it first shows, and stays.
Later {
    id: root

    required property bool shown

    visible: shown
    onShownChanged: if (shown) active = true
    Component.onCompleted: if (shown) active = true
}
