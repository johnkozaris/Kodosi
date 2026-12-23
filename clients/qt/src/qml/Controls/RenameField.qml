import Kodosi 1.0
import QtQuick

/// Renames a thing in its own place. It takes the keyboard when it shows, and ends when that goes elsewhere.
KTextField {
    id: root

    required property string name

    signal named(string name)
    signal ended()

    leftPadding: 8
    onVisibleChanged: {
        if (!visible)
            return;
        text = name;
        forceActiveFocus();
        selectAll();
    }
    onAccepted: {
        const wanted = text.trim();
        if (wanted.length > 0 && wanted !== name)
            named(wanted);
        ended();
    }
    onActiveFocusChanged: if (visible && !activeFocus) ended()
    Keys.onEscapePressed: ended()
}
