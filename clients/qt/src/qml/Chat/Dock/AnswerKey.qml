import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// Gives an agent one answer to what it asks.
KButton {
    id: root

    required property Models.SessionChat chat
    required property var ask
    required property var answer
    /// What scrolls the card of the question.
    required property Flickable viewport

    compact: true
    onVisualFocusChanged: if (visualFocus) viewport.positionViewAtChild(root, Flickable.Contain)
    onClicked: chat.answer(ask.version, answer)
}
