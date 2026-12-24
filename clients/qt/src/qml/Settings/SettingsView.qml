pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

Item {
    id: root

    /// The sections in the order of `Workbench.SettingsSection`, each with the page it opens.
    readonly property var sections: [
        { value: Models.Workbench.General, label: qsTr("General"), icon: "settings", page: general },
        { value: Models.Workbench.Terminal, label: qsTr("Terminal"), icon: "terminal", page: terminal },
        { value: Models.Workbench.Agents, label: qsTr("Agents"), icon: "agents", page: agents },
        { value: Models.Workbench.Dosi, label: "Dosi", icon: "dosi", page: dosi },
        { value: Models.Workbench.Browser, label: qsTr("Browser"), icon: "browser-a", page: browser },
        { value: Models.Workbench.Documents, label: qsTr("Documents"), icon: "live-doc", page: documents },
        { value: Models.Workbench.Account, label: qsTr("Account"), icon: "person", page: account },
        { value: Models.Workbench.Shortcuts, label: qsTr("Shortcuts"), icon: "command", page: shortcuts }
    ]

    /// A computer that waits for approval opens Settings at the place that approves it.
    function showApproval(): void {
        if (visible && Models.Account.signedIn && !Models.Account.ready)
            Models.Workbench.settingsSection = Models.Workbench.Account;
    }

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
                current: Models.Workbench.settingsSection
                onPicked: value => Models.Workbench.settingsSection = value
            }
            PlainLabel {
                color: KodosiTheme.danger
                text: Models.DesktopSettings.error
                visible: text.length > 0
                wraps: true
            }
            Loader {
                Layout.fillWidth: true
                sourceComponent: root.sections.find(section => section.value === Models.Workbench.settingsSection).page
            }
            Item { Layout.preferredHeight: 30 }
        }
    }
}
