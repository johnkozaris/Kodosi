pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

DosiFace {
    id: root

    required property string place
    readonly property bool unseen: Models.Dosi.unseen
    readonly property bool asking: Models.Dosi.asking
    property bool cuedUnseen: false
    property bool cuedAsking: false

    function cueUp(): void {
        if (asking && !cuedAsking)
            faceCue.rings += 1
        else if (unseen && !cuedUnseen && !asking)
            reacts += 1
        cuedAsking = asking
        cuedUnseen = unseen
    }

    Component.onCompleted: {
        cuedAsking = asking
        cuedUnseen = unseen
    }
    onUnseenChanged: Qt.callLater(cueUp)
    onAskingChanged: Qt.callLater(cueUp)

    readonly property point look: Fold.look(root, !Models.Dosi.busy)
    size: 20
    mood: Models.Dosi.mood
    lookX: look.x
    lookY: look.y
    opacity: faceSpot.hidden ? 0 : 1

    FoldSpot {
        id: faceSpot
        anchors.fill: parent
        key: "face"
        place: root.place
    }
    Cue {
        id: faceCue
        anchors.centerIn: parent
        width: root.headWidth
        height: root.size
        radius: root.headCorner
        ringColor: KodosiTheme.accent
    }
}
