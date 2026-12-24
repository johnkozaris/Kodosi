import QtQuick

/// A page, a sheet, a menu or a question that is made when someone first needs it.
Loader {
    active: false
    // What opens over the window takes no room in a layout.
    visible: item instanceof Item

    function made(): QtObject {
        active = true;
        return item;
    }
}
