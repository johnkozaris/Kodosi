pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

DosiFace {
    id: root

    required property string place
    readonly property int questions: Models.Dosi.status.questions
    readonly property bool news: Models.Dosi.status.news
    property int cuedQuestions: questions

    onQuestionsChanged: {
        if (questions > cuedQuestions)
            faceCue.rings += 1
        cuedQuestions = questions
    }
    onNewsChanged: if (news) reacts += 1

    readonly property point look: Fold.look(root, !Models.Dosi.busy)
    size: 20
    mood: Models.Dosi.status.mood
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
