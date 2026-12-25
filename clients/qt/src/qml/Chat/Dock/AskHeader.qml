import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// The head of what an agent asks: whose question it is, and what about.
RowLayout {
    id: root

    required property Models.SessionChat chat
    required property var session
    required property Look look
    property string sign: "hand"
    /// What the agent asks about, beside its mark.
    property string iconName: ""
    default property alias title: holder.data

    Layout.fillWidth: true
    spacing: 8

    AgentMark {
        size: 20
        program: root.chat.facts.agent || root.session.program || ""
        account: root.session.programAccount ?? -1
        working: false
    }
    RowLayout {
        id: holder

        Layout.fillWidth: true
        spacing: 6

        KIcon {
            Layout.preferredWidth: KodosiTheme.scaled(15)
            Layout.preferredHeight: KodosiTheme.scaled(11)
            visible: root.iconName.length > 0
            name: root.iconName
            color: root.look.inkFaint
        }
    }
    StatusSign {
        session: Models.Sessions.signNamed(root.sign)
        size: 14
        look: root.look
    }
}
