pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// The model of the agent with its effort and its mode.
ChatFactKey {
    id: root

    required property var facts
    required property var session
    required property string sessionId
    /// There is room for the words of the mode.
    required property bool named
    readonly property string agent: facts.agent || session.program || ""
    readonly property var launcher: works.launcher
    readonly property var models: launcher?.agents.find(entry => entry.agent === agent)?.models ?? null
    readonly property string model: facts.model || ""
    readonly property string modelName: {
        const label = models?.models.find(option => option.id === model)?.label;
        return label && label !== model ? label : facts.modelName || model;
    }
    readonly property var levels: models ? Models.Launcher.efforts(models, model) : []
    readonly property int level: levels.indexOf(facts.effort)
    readonly property string effortWords: level >= 0 ? Models.Agents.effort(facts.effort) : facts.effort || ""
    readonly property string modeWords: (facts.mode || "").length > 0 ? facts.modeLabel || "" : ""
    readonly property real wordsWidth: modeWords.length > 0 ? modeLabel.implicitWidth + mode.spacing : 0

    visible: model.length > 0 || modeWords.length > 0
    opens: model.length > 0 && works.changes
    boxed: opens
    Accessible.name: model.length > 0 ? qsTr("Model") : modeWords
    Accessible.description: [modelName, effortWords, modeWords].filter(part => part.length > 0).join(", ")
    tip: open ? "" : barsHover.hovered ? effortWords : modeHover.hovered && !named ? modeWords : opens ? qsTr("Model") : ""

    ChatModelChoice {
        id: works
        session: root.session
    }
    Models.AgentsLook {
        launcher: root.launcher
        models: root.agent
        active: root.visible
    }

    marks: [
        Footnote {
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(implicitWidth, 160)
            visible: root.model.length > 0
            text: root.modelName
            color: root.ink
            font.weight: Font.Medium
            elide: Text.ElideMiddle
        },
        EffortBars {
            anchors.verticalCenter: parent.verticalCenter
            visible: root.model.length > 0 && root.level >= 0
            level: root.level
            count: root.levels.length
            barWidth: 2
            lit: root.look.accent
            unlit: KodosiTheme.alpha(root.look.ink, 0.2)

            HoverHandler { id: barsHover }
        },
        Footnote {
            anchors.verticalCenter: parent.verticalCenter
            visible: root.model.length > 0 && root.level < 0 && text.length > 0
            text: root.effortWords
            color: root.ink
            font.weight: Font.Medium
        },
        Row {
            id: mode

            anchors.verticalCenter: parent.verticalCenter
            visible: root.modeWords.length > 0
            spacing: 4

            HoverHandler { id: modeHover }
            KIcon {
                anchors.verticalCenter: parent.verticalCenter
                size: KodosiTheme.scaled(12)
                name: root.facts.modeIcon || "ask"
                color: root.ink
            }
            Footnote {
                id: modeLabel

                anchors.verticalCenter: parent.verticalCenter
                visible: root.named
                text: root.modeWords
                color: root.ink
                font.weight: Font.Medium
            }
        },
        KIcon {
            anchors.verticalCenter: parent.verticalCenter
            visible: root.opens
            size: KodosiTheme.scaled(11)
            name: "chevron-down"
            color: root.open ? root.look.accentStrong : root.look.inkFaint
            rotation: root.open ? 180 : 0

            Behavior on rotation { NumberAnimation { duration: KodosiTheme.motionSnappy; easing.type: Easing.OutCubic } }
        }
    ]
    menu: ChatModelMenu {
        choice: works
        sessionId: root.sessionId
    }
}
