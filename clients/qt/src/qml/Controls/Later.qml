import QtQuick

/// A page, a sheet, a menu or a question that is made when someone first needs it.
Loader {
    active: false

    function made(): QtObject {
        active = true;
        return item;
    }
}
