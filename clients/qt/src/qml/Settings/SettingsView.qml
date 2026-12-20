pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    /// The sections in the order of `DesktopState.SettingsSection`, each with the page it opens.
    readonly property var sections: [
        { value: Models.DesktopState.General, key: "general", label: qsTr("General"), icon: "settings", page: general },
        { value: Models.DesktopState.Terminal, key: "terminal", label: qsTr("Terminal"), icon: "terminal", page: terminal },
        { value: Models.DesktopState.Agents, key: "agents", label: qsTr("Agents"), icon: "agents", page: agents },
        { value: Models.DesktopState.Dosi, key: "dosi", label: "Dosi", icon: "dosi", page: dosi },
        { value: Models.DesktopState.Browser, key: "browser", label: qsTr("Browser"), icon: "browser-a", page: browser },
        { value: Models.DesktopState.Documents, key: "documents", label: qsTr("Documents"), icon: "live-doc", page: documents },
        { value: Models.DesktopState.Account, key: "account", label: qsTr("Account"), icon: "person", page: account },
        { value: Models.DesktopState.Shortcuts, key: "shortcuts", label: qsTr("Shortcuts"), icon: "command", page: shortcuts }
    ]

    /// A computer that waits for approval opens Settings at the place that approves it.
    function showApproval(): void {
        if (visible && Models.Account.signedIn && !Models.Devices.localDeviceEnrolled)
            Models.DesktopState.settingsSection = Models.DesktopState.Account;
    }

    Accessible.id: objectName
    objectName: "panel.settings"

    onVisibleChanged: showApproval()
    Component.onCompleted: showApproval()

    Component { id: general; GeneralSettings {} }
    Component { id: terminal; TerminalSettings {} }
    Component { id: agents; AgentSettings {} }
    Component { id: dosi; DosiSettings { page: scroll } }
    Component { id: browser; BrowserSettings {} }
    Component { id: documents; DocumentSettings {} }
    Component { id: account; AccountSettings {} }
    Component { id: shortcuts; ShortcutSettings {} }

    KScrollView {
        id: scroll
        anchors.fill: parent
        contentWidth: availableWidth

        ColumnLayout {
            x: Math.max(36, (scroll.availableWidth - width) / 2)
            width: Math.min(700, scroll.availableWidth - 72)
            spacing: 22

            PlainLabel {
                Layout.fillWidth: true
                Layout.topMargin: 50
                font.pixelSize: KodosiTheme.fontLarge
                font.weight: Font.DemiBold
                font.letterSpacing: -0.6
                text: qsTr("Settings")
            }
            SectionBar {
                Layout.fillWidth: true
                Layout.topMargin: -6
                sections: root.sections
                current: Models.DesktopState.settingsSection
                onPicked: value => Models.DesktopState.settingsSection = value
            }
            PlainLabel {
                Layout.fillWidth: true
                color: KodosiTheme.danger
                text: Models.Appearance.settingsError
                visible: text.length > 0
                wrapMode: Text.WordWrap
            }
            Loader {
                Layout.fillWidth: true
                sourceComponent: root.sections.find(section => section.value === Models.DesktopState.settingsSection).page
            }
            Item { Layout.preferredHeight: 30 }
        }
    }
}
