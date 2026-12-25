import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Kodosi 1.0
import Kodosi.Models 1.0 as Models

/// A session of the project while none is open: what runs in it, on which computer, and who watches.
KKey {
    id: root

    required property string modelData
    readonly property var session: Models.Sessions.of(modelData).fields
    readonly property var viewers: Identity.viewers(session)
    readonly property string summary: Models.DesktopSettings.summaryFirst ? session.summary || "" : ""

    signal menuAsked(position: point)

    implicitHeight: 62
    radius: KodosiTheme.radiusLg
    give: 0.98
    Accessible.name: session.name || ""
    background: Raised { radius: KodosiTheme.radiusLg; fill: root.hovered ? KodosiTheme.lifted : KodosiTheme.raised; elevation: root.hovered ? 2 : 1 }
    contentItem: RowLayout {
        spacing: 12

        AgentMark { Layout.leftMargin: 12; program: root.session.program || ""; size: 32; session: root.session }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2

            PlainLabel { Layout.fillWidth: true; text: root.summary || root.session.name || ""; font.weight: Font.DemiBold }
            RowLayout {
                spacing: 5

                KIcon { size: KodosiTheme.scaled(11); name: Models.Devices.computerIcons[root.session.hostDeviceId || ""] || "machines"; color: KodosiTheme.inkFaint }
                ActivityLine {
                    Layout.fillWidth: true
                    session: root.session
                    words: root.session.condition || (root.summary.length > 0 ? root.session.name : root.session.activity || root.session.hostLabel) || ""
                    color: root.session.wrong === true ? KodosiTheme.caution : KodosiTheme.inkMuted
                }
            }
        }
        HelperMarks {
            Layout.rightMargin: sign.visible || root.viewers.length > 0 ? 0 : 12
            session: root.session
        }
        StatusSign {
            id: sign

            Layout.rightMargin: root.viewers.length > 0 ? 0 : 12
            session: root.session
            size: 13
        }
        AvatarStack { Layout.rightMargin: 12; visible: root.viewers.length > 0; userIds: root.viewers; size: 20; limit: 2; ring: KodosiTheme.raised }
    }
    onClicked: Models.SessionOpener.activateInProject(modelData)
    T.ContextMenu.onRequested: position => {
        if (session.isOwner === true)
            menuAsked(position)
    }
}
