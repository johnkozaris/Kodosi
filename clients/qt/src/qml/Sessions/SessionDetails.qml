pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

KSheet {
    id: root

    property string sessionId: ""
    readonly property var session: Models.Sessions.of(sessionId).fields
    readonly property bool shareable: session.isOwner === true
    readonly property string sharing: session.projectName ? qsTr("Shared with project %1").arg(session.projectName)
        : (session.sharedWith || []).length === 1 ? qsTr("Shared with %1").arg(Identity.personName(session.sharedWith[0]))
        : (session.sharedWith || []).length > 1 ? qsTr("Shared with %1 people").arg(session.sharedWith.length)
        : session.isOwner === false ? qsTr("Shared by %1").arg(session.ownerName || qsTr("a friend"))
        : qsTr("Not shared")

    function openSession(id: string): void {
        sessionId = id;
        open();
    }

    padding: 20

    onSessionChanged: if (!session.id) close()

    contentItem: ColumnLayout {
        spacing: 16

        RowLayout {
            spacing: 12

            AgentMark { program: root.session.program || ""; size: 40; session: root.session }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 1

                LineInput {
                    id: name
                    Layout.fillWidth: true
                    text: root.session.name || ""
                    font.pixelSize: KodosiTheme.fontTitle
                    font.weight: Font.DemiBold
                    readOnly: root.session.isOwner !== true
                    Accessible.name: qsTr("Session name")
                    onEditingFinished: {
                        if (!readOnly && text.trim().length > 0 && text.trim() !== root.session.name)
                            Models.SessionActions.rename(root.sessionId, text);
                        else
                            text = Qt.binding(() => root.session.name || "");
                    }
                    Keys.onEscapePressed: { text = Qt.binding(() => root.session.name || ""); focus = false; }

                    Rectangle {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.top: parent.bottom
                        height: 1.5
                        color: KodosiTheme.accent
                        visible: name.activeFocus
                    }
                }
                Footnote {
                    text: Models.Agents.label(root.session.program || "")
                }
            }
            KIconButton {
                Accessible.name: qsTr("Close")
                glyph: "close"

                onClicked: root.close()
            }
        }
        ListGroup {
            Layout.fillWidth: true

            ListRow {
                iconName: Models.Devices.computerIcons[root.session.hostDeviceId || ""] || "machines"
                tint: KodosiTheme.tileTeal
                title: root.session.hostLabel || ""
                subtitle: root.session.isOwner === false && root.session.ownerName ? root.session.ownerName
                    : root.session.direct === true ? qsTr("Straight connection") : ""
            }
            ListRow {
                visible: !!root.session.placeKind || root.session.root === true
                iconName: root.session.placeKind === "container" || root.session.placeKind === "vm" ? "container"
                    : root.session.placeKind ? "server" : "hash"
                tint: root.session.placeKind ? KodosiTheme.tileGraphite : KodosiTheme.tileAmber
                title: root.session.placeLabel || qsTr("Runs as root")
                subtitle: root.session.placeKind && root.session.root === true ? qsTr("As root") : ""
            }
            ListRow {
                visible: !!root.session.displayDirectory
                iconName: "folder"
                tint: KodosiTheme.tileAmber
                title: root.session.folderName || ""
                subtitle: root.session.displayDirectory || ""

                KButton {
                    compact: true
                    text: qsTr("Open")
                    visible: root.session.kind === "local" && !!root.session.workingDirectory

                    onClicked: Models.DesktopFiles.openPath(root.session.workingDirectory)
                }
            }
            ListRow {
                iconName: "shared"
                tint: KodosiTheme.tileBlue
                title: root.sharing
                subtitle: qsTr("Encrypted end to end")

                KButton {
                    compact: true
                    variant: KButton.Tinted
                    text: qsTr("Share…")
                    visible: root.shareable

                    onClicked: {
                        root.close();
                        Ask.share(root.sessionId);
                    }
                }
                KButton {
                    compact: true
                    variant: KButton.Ghost
                    text: qsTr("Leave…")
                    visible: root.session.isOwner === false && !root.session.projectId

                    onClicked: (leaveConfirmation.made() as Question).open()
                }
            }
        }
        Footnote {
            text: root.session.message || ""
            visible: !!root.session.message
            wraps: true
        }
    }
    Later {
        id: leaveConfirmation
        sourceComponent: Question {
            destructive: true
            title: qsTr("Leave %1?").arg(root.session.name || "")
            message: qsTr("You lose access until the owner shares it again. The session keeps running.")

            onAccepted: {
                Models.SessionActions.leave(root.sessionId);
                root.close();
            }
            action: qsTr("Leave")
        }
    }
}
