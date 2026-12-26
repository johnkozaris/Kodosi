pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// All that stands in a message of a person, whoever sent it.
Column {
    id: root

    required property var line
    required property bool noteOpen
    required property Models.SessionChat chat
    required property Look look
    required property real widest
    readonly property var parts: Mentions.said(line.text || "", line.mentions || [])
    /// What a screen reader says.
    readonly property string words: [(handed.item as ChatHandOff)?.words, Mentions.plain(parts)].filter(Boolean).join(", ")

    signal linkActivated(string link)
    signal noteToggled
    signal pictureOpened(string name)

    spacing: 8

    Loader {
        id: handed

        visible: active
        active: !!root.line.handoff
        sourceComponent: ChatHandOff {
            handoff: root.line.handoff
            look: root.look
            widest: root.widest
        }
    }
    ChatPictures {
        chat: root.chat
        pictures: root.line.pictures || []
        room: root.widest
        look: root.look
        onOpened: name => root.pictureOpened(name)
    }
    MentionText {
        visible: root.parts.length > 0
        width: Math.min(implicitWidth, root.widest)
        text: Prose.styled(Mentions.html(root.parts, "", root.look), root.look)
        parts: root.parts
        look: root.look
        Accessible.ignored: true
        onLinkActivated: link => root.linkActivated(link)
    }
    Loader {
        visible: active
        active: !!root.line.fromNote
        sourceComponent: ChatFromNote {
            note: root.line.fromNote
            open: root.noteOpen
            look: root.look
            widest: root.widest
            onToggleRequested: root.noteToggled()
        }
    }
    ChatFiles {
        files: root.line.files || []
        widest: root.widest
        look: root.look
    }
}
