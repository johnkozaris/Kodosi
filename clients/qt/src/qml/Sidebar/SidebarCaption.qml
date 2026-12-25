pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

/// The small line below the name of a session: why a person cannot use it as usual, or where it works and what it does.
Loader {
    id: root

    required property var session
    required property string words
    /// The list arranges itself. The words change without their motion then.
    required property bool instant
    readonly property bool placed: !!session.placeKind && !session.condition
    readonly property bool busy: words.length > 0 || session.progress >= 0

    active: placed || busy
    visible: active
    sourceComponent: Item {
        id: line

        implicitHeight: Math.max(place.implicitHeight, activity.implicitHeight)

        SessionPlace {
            id: place
            width: Math.min(implicitWidth, root.busy ? line.width * 0.6 : line.width)
            height: line.height
            session: root.session
            color: KodosiTheme.inkFaint
        }
        Caption {
            id: dot
            x: place.width + 4
            anchors.verticalCenter: parent.verticalCenter
            visible: root.placed && root.busy
            text: "\u00b7"
        }
        ActivityLine {
            id: activity
            x: root.placed ? dot.x + dot.implicitWidth + 4 : 0
            width: Math.max(0, line.width - x)
            height: line.height
            session: root.session
            words: root.words
            color: root.session.wrong === true ? KodosiTheme.caution : KodosiTheme.inkFaint
            pixelSize: KodosiTheme.fontCaption
            instant: root.instant
        }
    }
}
