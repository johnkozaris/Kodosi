pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// You and your devices.
ColumnLayout {
    id: root

    readonly property var ownedProjects: Models.Projects.projects
        .filter(project => project.ownerUserId === Models.Account.userId)
        .map(project => project.name)

    spacing: 18

    Connections {
        function onDeletionChanged() {
            if (Models.Account.deleting)
                Models.DesktopFiles.openWebUrl(Models.Account.deletionUri)
        }

        target: Models.Account
    }

    ListGroup {
        Layout.fillWidth: true
        footer: {
            const folder = Models.Account.credentialFolder;
            switch (Models.Account.credentialStore) {
            case "keychain":
                return qsTr("Kodosi keeps your sign-in in the system keychain.");
            case "privateFile":
                return qsTr("Kodosi keeps your sign-in in private files in %1.").arg(folder);
            case "protectedFile":
                return qsTr("Kodosi keeps your sign-in in files that Windows protects for you, in %1.").arg(folder);
            default:
                return "";
            }
        }

        ListRow {
            title: Models.Account.signedIn ? Identity.selfName
                : Models.Account.restoring.length > 0 ? qsTr("Signing in again") : qsTr("Not signed in")
            subtitle: {
                if (Models.Account.signedIn)
                    return qsTr("Signed in");
                if (Models.Account.restoring === "offline")
                    return qsTr("Kodosi signs you in when it reaches the server.");
                if (Models.Account.restoring === "updateRequired")
                    return qsTr("Update Kodosi to sign in.");
                if (Models.Account.restoring === "unavailable")
                    return qsTr("The Kodosi server does not answer. Kodosi tries again.");
                if (Models.Account.restoring === "unreadable")
                    return Models.Account.credentialStore === "keychain" ? qsTr("Unlock the keychain. Kodosi tries again.")
                        : qsTr("Kodosi cannot read your sign-in in %1.").arg(Models.Account.credentialFolder);
                return qsTr("Your sessions work without an account.");
            }
            leading: Item {
                implicitWidth: 32
                implicitHeight: 32
                PersonAvatar { visible: Models.Account.signedIn; name: Identity.selfName; isSelf: true; size: 32 }
                IconTile { visible: !Models.Account.signedIn; iconName: "person.fill"; tint: KodosiTheme.tileGraphite; size: 32 }
            }

            KButton {
                Accessible.id: objectName
                variant: Models.Account.signedIn ? KButton.Secondary : KButton.Primary
                enabled: !Models.Account.signingIn
                working: Models.Account.signingIn
                objectName: "panel.settings.account"
                text: Models.Account.signedIn ? qsTr("Sign out…") : Models.Account.signingIn ? qsTr("Signing in…")
                    : Models.Account.restoring.length > 0 ? qsTr("Try again") : qsTr("Sign in")

                onClicked: Models.Account.signedIn ? signOutConfirmation.open() : Models.DesktopState.signInRequested()
            }
        }
    }
    DeviceSettings {
        Layout.fillWidth: true
        visible: Models.Account.signedIn
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.Account.signedIn

        ListRow {
            title: Models.Account.deleting ? qsTr("Confirm the deletion in your browser") : qsTr("Delete your account")
            subtitle: Models.Account.deleting
                ? qsTr("Kodosi waits for your confirmation on the page.")
                : qsTr("Removes your account, devices and friends.")

            KButton {
                Accessible.id: objectName
                compact: true
                visible: !Models.Account.deleting
                variant: KButton.Danger
                objectName: "panel.settingsView.delete-account"
                text: qsTr("Delete…")

                onClicked: deleteConfirmation.open()
            }
            KButton {
                Accessible.id: objectName
                compact: true
                visible: Models.Account.deleting
                variant: KButton.Secondary
                objectName: "panel.settingsView.deletion-page"
                text: qsTr("Open the page")

                onClicked: Models.DesktopFiles.openWebUrl(Models.Account.deletionUri)
            }
            KButton {
                Accessible.id: objectName
                compact: true
                visible: Models.Account.deleting
                variant: KButton.Ghost
                objectName: "panel.settingsView.deletion-cancel"
                text: qsTr("Cancel")

                onClicked: Models.Account.cancelDeletion()
            }
        }
    }
    SignOutDialog {
        id: signOutConfirmation
    }
    KDialog {
        id: deleteConfirmation

        destructive: true
        standardButtons: Dialog.Ok | Dialog.Cancel
        title: qsTr("Delete your Kodosi account?")
        onOpened: standardButton(Dialog.Ok).text = qsTr("Delete Account")

        onAccepted: Models.Account.deleteAccount()

        PlainLabel {
            color: KodosiTheme.inkMuted
            text: [qsTr("Kodosi deletes your devices, friends and sharing. What you wrote in other projects stays there.")]
                .concat(root.ownedProjects.length > 0
                    ? [qsTr("These projects close for everyone in them: %1.").arg(root.ownedProjects.join(", "))]
                    : [])
                .concat([qsTr("Your notes stay on this device."),
                    qsTr("The sessions on this computer keep running. You cannot undo this.")])
                .join("\n\n")
            width: 380
            wrapMode: Text.WordWrap
        }
    }
}
