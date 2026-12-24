import Kodosi 1.0
import QtQuick

/// Renames a thing in its own place. It is there while the person writes, takes the keyboard, and ends when that goes elsewhere.
KTextField {
    required property string name

    signal named(string name)
    signal ended()

    leftPadding: 8
    Component.onCompleted: {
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
    onActiveFocusChanged: if (!activeFocus) ended()
    Keys.onEscapePressed: ended()
}
