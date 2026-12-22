pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Signing in, over the place the person is in: the browser, then Kodosi, then this computer's approval.
KPopover {
    id: root

    /// Where the sign-in stands: starting, browser, connecting, computer, done or failed.
    readonly property string stage: {
        if (Models.Account.signedIn)
            return Models.Devices.localDeviceEnrolled ? "done" : "computer";
        if (Models.Account.signInPage.length > 0)
            return "browser";
        if (Models.Account.signingIn)
            return "connecting";
        return Models.AppState.error.length > 0 ? "failed" : "starting";
    }
    readonly property bool pending: stage !== "done" && stage !== "failed"
    /// The steps behind the person. A failure keeps the count it had.
    readonly property int completed: stage === "failed" ? reached
        : stage === "starting" ? 0 : stage === "browser" ? 1 : stage === "done" ? 3 : 2
    property int reached: 0
    /// Open, with nothing under way and nothing failed: the sheet starts the sign-in.
    readonly property bool idle: opened && stage === "starting"

    /// Return ends the sheet once the person is in.
    function finish(): bool {
        if (stage === "done")
            close();
        return stage === "done";
    }

    closePolicy: Popup.CloseOnEscape
    focus: true
    modal: true
    objectName: "signIn"
    padding: 24
    parent: Overlay.overlay
    radius: KodosiTheme.radiusSheet
    elevation: 3
    fill: KodosiTheme.surface
    width: Math.min(460, parent ? parent.width - 32 : 460)
    x: parent ? (parent.width - width) / 2 : 0
    y: parent ? (parent.height - height) / 2 : 0

    onAboutToShow: Models.AppState.clearError()
    onAboutToHide: approval.recovering = false
    onOpened: contentItem.forceActiveFocus()
    onIdleChanged: {
        if (idle)
            Models.Account.login();
    }
    onCompletedChanged: reached = completed
    onClosed: {
        if (stage === "failed")
            Models.AppState.clearError();
        else if (!Models.Account.signedIn)
            Models.Account.cancelLogin();
    }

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
                objectName: "signIn.close"
                Accessible.id: objectName
                Accessible.name: qsTr("Close")
                onClicked: root.close()
            }
        }
        SignInTrack {
            Layout.alignment: Qt.AlignHCenter
            Layout.maximumWidth: 360
            completed: root.completed
            working: root.pending
        }
        ColumnLayout {
            Layout.fillWidth: true
            Layout.minimumHeight: 104
            spacing: 16

            Item { Layout.fillHeight: true }
            Caption {
                visible: root.stage === "starting" || root.stage === "connecting"
                text: qsTr("Connecting your account")
            }
            Caption {
                visible: root.stage === "browser"
                text: qsTr("Continue in your browser")
            }
            KButton {
                Layout.alignment: Qt.AlignHCenter
                visible: root.stage === "browser"
                compact: true
                variant: KButton.Ghost
                iconName: "open"
                objectName: "signIn.open"
                Accessible.id: objectName
                text: qsTr("Open the browser again")
                onClicked: Models.DesktopFiles.openWebUrl(Models.Account.signInPage)
            }
            DeviceApproval {
                id: approval

                Layout.fillWidth: true
                visible: root.stage === "computer"
            }
            PlainLabel {
                Layout.fillWidth: true
                visible: root.stage === "failed"
                objectName: "signIn.error"
                Accessible.id: objectName
                text: Models.AppState.error
                color: KodosiTheme.danger
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
            }
            ColumnLayout {
                Layout.fillWidth: true
                visible: root.stage === "done"
                spacing: 6

                PlainLabel {
                    Layout.fillWidth: true
                    text: qsTr("You are in")
                    font.pixelSize: KodosiTheme.fontTitle
                    font.weight: Font.DemiBold
                    horizontalAlignment: Text.AlignHCenter
                }
                PlainLabel {
                    Layout.fillWidth: true
                    text: qsTr("Share a session or make a project.")
                    color: KodosiTheme.inkMuted
                    font.pixelSize: KodosiTheme.fontFootnote
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.WordWrap
                }
            }
            Item { Layout.fillHeight: true }
        }
        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Item { Layout.fillWidth: true }
            KButton {
                visible: root.stage !== "done"
                variant: KButton.Ghost
                objectName: "signIn.cancel"
                Accessible.id: objectName
                text: root.stage === "failed" ? qsTr("Close") : root.stage === "computer" ? qsTr("Not now") : qsTr("Cancel")
                onClicked: root.close()
            }
            KButton {
                visible: root.stage === "failed"
                variant: KButton.Primary
                objectName: "signIn.retry"
                Accessible.id: objectName
                text: qsTr("Try again")
                onClicked: Models.AppState.clearError()
            }
            KButton {
                visible: root.stage === "done"
                variant: KButton.Primary
                objectName: "signIn.done"
                Accessible.id: objectName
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
