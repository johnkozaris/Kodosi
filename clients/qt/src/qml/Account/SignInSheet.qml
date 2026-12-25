pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Signing in, over the place the person is in: the browser, then Kodosi, then this computer's approval.
KSheet {
    id: root

    readonly property string step: Models.Account.step
    readonly property bool failed: step === "signedOut" && Models.Account.message.length > 0
    /// The notice above the window repeats what the sheet says.
    readonly property bool saidTwice: opened && failed && Models.AppState.error.length > 0
    readonly property bool done: Models.Account.ready
    /// Somebody is signed in, but no device of theirs trusts this one yet.
    readonly property bool approves: Models.Account.signedIn && !done && !connects
    readonly property bool connects: step === "restoring" || step === "opening" || step === "finishing" || (step === "signedOut" && !failed)

    /// Return ends the sheet once the person is in.
    function finish(): bool {
        if (done)
            close();
        return done;
    }

    closePolicy: Popup.CloseOnEscape
    padding: 24
    fill: KodosiTheme.surface

    onAboutToHide: approval.recovering = false
    onOpened: contentItem.forceActiveFocus()
    onAboutToShow: {
        if (!Models.Account.signedIn)
            Models.Account.login();
    }
    onSaidTwiceChanged: if (saidTwice) Models.AppState.clearError()
    onClosed: if (!Models.Account.signedIn && !failed) Models.Account.cancelLogin()

    contentItem: ColumnLayout {
        spacing: 26
        Keys.onReturnPressed: event => event.accepted = root.finish()
        Keys.onEnterPressed: event => event.accepted = root.finish()

        RowLayout {
            Layout.fillWidth: true

            Wordmark { size: 15 }
            Item { Layout.fillWidth: true }
            KIconButton {
                glyph: "close"
                Accessible.name: qsTr("Close")
                onClicked: root.close()
            }
        }
        SignInTrack {
            Layout.alignment: Qt.AlignHCenter
            Layout.maximumWidth: 360
            completed: Models.Account.state.done
            working: !root.done && !root.failed
        }
        ColumnLayout {
            Layout.fillWidth: true
            Layout.minimumHeight: 104
            spacing: 16

            Item { Layout.fillHeight: true }
            Caption {
                visible: root.connects
                text: Models.Account.message.length > 0 ? Models.Account.message : qsTr("Connecting your account")
            }
            Caption {
                visible: root.step === "browser"
                text: qsTr("Continue in your browser")
            }
            KButton {
                Layout.alignment: Qt.AlignHCenter
                visible: root.step === "browser" && !!Models.Account.state.page
                compact: true
                variant: KButton.Ghost
                iconName: "open"
                text: qsTr("Open the browser again")
                onClicked: Models.DesktopFiles.openWebUrl(Models.Account.state.page)
            }
            DeviceApproval {
                id: approval

                Layout.fillWidth: true
                visible: root.approves
            }
            PlainLabel {
                visible: root.failed
                text: Models.Account.message
                color: KodosiTheme.danger
                horizontalAlignment: Text.AlignHCenter
                wraps: true
            }
            ColumnLayout {
                Layout.fillWidth: true
                visible: root.done
                spacing: 6

                PlainLabel {
                    Layout.fillWidth: true
                    text: qsTr("You are in")
                    font.pixelSize: KodosiTheme.fontTitle
                    font.weight: Font.DemiBold
                    horizontalAlignment: Text.AlignHCenter
                }
                Footnote {
                    text: qsTr("Share a session or make a project.")
                    horizontalAlignment: Text.AlignHCenter
                    wraps: true
                }
            }
            Item { Layout.fillHeight: true }
        }
        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Item { Layout.fillWidth: true }
            KButton {
                visible: !root.done
                variant: KButton.Ghost
                text: root.failed ? qsTr("Close") : root.approves ? qsTr("Not now") : qsTr("Cancel")
                onClicked: root.close()
            }
            KButton {
                visible: root.failed
                variant: KButton.Primary
                text: qsTr("Try again")
                onClicked: Models.Account.login()
            }
            KButton {
                visible: root.done
                variant: KButton.Primary
                text: qsTr("Done")
                onClicked: root.close()
            }
        }
    }

    /// A line that says what the sheet waits for, centred in the row it fills.
    component Caption: RowLayout {
        property alias text: words.text

        Layout.fillWidth: true
        spacing: 8

        Item { Layout.fillWidth: true }
        Spinner { size: 12 }
        PlainLabel { id: words }
        Item { Layout.fillWidth: true }
    }
}
