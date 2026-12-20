pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    readonly property var sharing: Models.Canvas.screenSharing

    function refresh(): void {
        if (visible && Window.active)
            Models.Canvas.refreshScreenSharing();
    }

    spacing: 18

    onVisibleChanged: refresh()
    Window.onActiveChanged: refresh()
    Component.onCompleted: refresh()

    ListGroup {
        Layout.fillWidth: true
        title: qsTr("Look")

        ListRow {
            title: qsTr("Appearance")

            SegmentedPill {
                compact: true
                identifier: "settings.appearance"
                options: [
                    { value: Models.Appearance.System, label: qsTr("Auto") },
                    { value: Models.Appearance.Light, label: qsTr("Light"), icon: "sun" },
                    { value: Models.Appearance.Dark, label: qsTr("Dark"), icon: "moon" }
                ]
                currentValue: Models.Appearance.preference
                onActivated: value => Models.Appearance.setPreference(value)
            }
        }
        ListRow {
            title: qsTr("Text size")

            SegmentedPill {
                compact: true
                identifier: "settings.textSize"
                options: [
                    { value: Models.Appearance.Small, label: qsTr("Small") },
                    { value: Models.Appearance.Normal, label: qsTr("Normal") },
                    { value: Models.Appearance.Large, label: qsTr("Large") },
                    { value: Models.Appearance.Larger, label: qsTr("Larger") }
                ]
                currentValue: Models.Appearance.textSize
                onActivated: value => Models.Appearance.setTextSize(value)
            }
        }
        ListRow {
            title: qsTr("App font")

            SegmentedPill {
                compact: true
                identifier: "settings.appFont"
                options: [
                    { value: Models.Appearance.SystemFont, label: qsTr("System") },
                    { value: Models.Appearance.KodosiFont, label: "Kodosi" }
                ]
                currentValue: Models.Appearance.appFont
                onActivated: value => Models.Appearance.setAppFont(value)
            }
        }
        SwitchRow {
            title: qsTr("Reduce motion")
            subtitle: Models.Appearance.systemReducesMotion ? qsTr("On in the system settings") : ""
            enabled: !Models.Appearance.systemReducesMotion
            identifier: "settings.reduceMotion"
            on: Models.Appearance.reduceMotion
            onSwitched: wanted => Models.Appearance.setReducesMotion(wanted)
        }
    }
    ListGroup {
        Layout.fillWidth: true
        title: qsTr("Language and window")

        ListRow {
            title: qsTr("Language")
            subtitle: Models.DesktopSettings.nextLanguage !== Models.DesktopSettings.currentLanguage
                ? qsTr("Quit and reopen Kodosi to switch to %1.").arg(Models.DesktopSettings.languageName(Models.DesktopSettings.nextLanguage))
                : ""

            KPicker {
                objectName: "settings.language"
                values: [{ value: "", label: qsTr("Same as the system") }].concat(Models.DesktopSettings.languages
                    .map(entry => ({ value: entry.tag, label: entry.name })))
                current: Models.DesktopSettings.language
                onPicked: value => Models.DesktopSettings.language = value
            }
        }
        SwitchRow {
            title: qsTr("Keep running when the window closes")
            subtitle: !Models.DesktopSettings.keepRunning ? qsTr("Closing the window quits Kodosi.")
                : Models.Tray.available ? qsTr("Your sessions keep running, and Kodosi stays in the system tray.")
                : qsTr("Your sessions keep running. Open Kodosi again to see them.")
            identifier: "settings.keepRunning"
            on: Models.DesktopSettings.keepRunning
            onSwitched: wanted => Models.DesktopSettings.keepRunning = wanted
        }
        SwitchRow {
            title: qsTr("Group unread sessions below Projects")
            identifier: "settings.groupUnreads"
            on: Models.DesktopState.groupUnreads
            onSwitched: wanted => Models.DesktopState.groupUnreads = wanted
        }
        SwitchRow {
            title: qsTr("Open the canvas by itself")
            subtitle: Models.DesktopSettings.opensCanvas
                ? qsTr("The canvas opens when an agent shows or changes something on it, unless you closed it.")
                : qsTr("You open the canvas yourself. Its keys show what is new.")
            wholeSubtitle: true
            identifier: "settings.opensCanvas"
            on: Models.DesktopSettings.opensCanvas
            onSwitched: wanted => Models.DesktopSettings.opensCanvas = wanted
        }
    }
    ListGroup {
        Layout.fillWidth: true
        title: qsTr("This computer")

        SwitchRow {
            title: qsTr("Notifications")
            subtitle: qsTr("When an agent needs you, finishes or fails")
            identifier: "settings.notifies"
            on: Models.DesktopSettings.notifies
            onSwitched: wanted => Models.DesktopSettings.notifies = wanted
        }
        SwitchRow {
            visible: root.sharing.available === true
            title: qsTr("Let my other devices see and control this computer")
            subtitle: qsTr("Kodosi shows who is watching and lets you stop it.")
            wholeSubtitle: true
            identifier: "settings.screen.share"
            on: root.sharing.allowed === true
            onSwitched: wanted => Models.Canvas.shareScreen(wanted)
        }
        ListRow {
            visible: root.sharing.available === true && root.sharing.allowed === true && !!root.sharing.access
                && (root.sharing.access.screen === false || root.sharing.access.input === false)
            title: qsTr("Allow on this computer")

            KButton {
                Accessible.id: objectName
                compact: true
                objectName: "settings.screen.allow"
                text: qsTr("Allow…")

                onClicked: Models.Canvas.shareScreen(true)
            }
        }
    }
    PlainLabel {
        Layout.fillWidth: true
        visible: root.sharing.available === true && Models.Canvas.screenProblem.length > 0
        text: Models.Canvas.screenProblem
        color: KodosiTheme.ink
        wrapMode: Text.WordWrap
        padding: 10
        leftPadding: 12
        background: Raised {
            radius: KodosiTheme.radiusMd
        }
    }
    ListGroup {
        Layout.fillWidth: true
        title: qsTr("About")

        ListRow {
            title: qsTr("Version %1").arg(Qt.application.version)
        }
        SwitchRow {
            title: qsTr("Update automatically")
            subtitle: Models.DesktopSettings.updatesAutomatically
                ? qsTr("Kodosi installs updates while nobody is using it.")
                : qsTr("Kodosi installs updates when you restart it.")
            identifier: "settings.updatesAutomatically"
            on: Models.DesktopSettings.updatesAutomatically
            onSwitched: wanted => Models.DesktopSettings.updatesAutomatically = wanted
        }
        ListRow {
            id: linkRow

            leading: Flow {
                width: linkRow.width - 24
                spacing: 18

                Repeater {
                    model: [
                        { page: "privacy", title: qsTr("Privacy policy") },
                        { page: "terms", title: qsTr("Terms of use") },
                        { page: "support", title: qsTr("Support") }
                    ]

                    AbstractButton {
                        id: link

                        required property var modelData

                        objectName: "panel.settingsView." + modelData.page
                        Accessible.id: objectName
                        Accessible.name: modelData.title
                        Accessible.role: Accessible.Link
                        activeFocusOnTab: true
                        hoverEnabled: true
                        padding: 0
                        bottomPadding: 6
                        topPadding: 6

                        contentItem: Row {
                            spacing: 6

                            PlainLabel {
                                text: link.modelData.title
                                color: link.hovered ? KodosiTheme.accentStrong : KodosiTheme.ink
                                font.weight: Font.Medium

                                Behavior on color { ColorAnimation { duration: KodosiTheme.motionHover } }
                            }
                            KIcon {
                                anchors.verticalCenter: parent.verticalCenter
                                width: KodosiTheme.scaled(11)
                                height: KodosiTheme.scaled(11)
                                name: "open"
                                color: KodosiTheme.inkFaint
                            }
                        }

                        KFocusIndicator { active: link.visualFocus }

                        onClicked: Qt.openUrlExternally("https://kodosi.com/" + modelData.page)
                    }
                }
            }
        }
    }
}
