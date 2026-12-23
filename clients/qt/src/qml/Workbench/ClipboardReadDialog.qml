import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic

Question {
    property string sessionName: ""
    property bool allow: false

    signal answered(bool allowed)

    title: qsTr("Let a program read your clipboard?")
    message: qsTr("A program in %1 asks for the text that you copied.").arg(sessionName)
    action: qsTr("Allow")
    onAboutToShow: {
        allow = false;
        standardButton(Dialog.Cancel).text = qsTr("Don't Allow");
    }
    onAccepted: allow = true
    onClosed: answered(allow)
}
