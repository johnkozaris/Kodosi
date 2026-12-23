import QtQml
import QtQuick.Controls.Basic

/// Puts one item for each entry of a list into a menu, behind the first `after` items that it has anyway.
Instantiator {
    id: root

    required property Menu menu
    property int after: 0

    onObjectAdded: (index, item) => root.menu.insertItem(root.after + index, item)
    onObjectRemoved: (index, item) => root.menu.removeItem(item)
}
