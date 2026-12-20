pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    readonly property string signInNotice: qsTr("Agents in your private sessions on this computer can use copied sign-ins. Passkeys stay in your browser.")
    readonly property bool busy: Models.BrowserSettings.work.length > 0
    readonly property bool settable: Models.BrowserSettings.known && !busy

    /// Saves the browser's privacy choices with `changes` over what is set now.
    function setPrivacy(changes: var): void {
        const next = Object.assign({ formPredictions: Models.BrowserSettings.formPredictions,
            crossSiteCookies: Models.BrowserSettings.crossSiteCookies, adblock: Models.BrowserSettings.adblock,
            excludedHosts: Models.BrowserSettings.excludedHosts }, changes);
        Models.BrowserSettings.setPrivacy(next.formPredictions, next.crossSiteCookies, next.adblock, next.excludedHosts);
    }

    spacing: 18

    onVisibleChanged: {
        if (visible)
            Models.BrowserSettings.open();
    }

    ListGroup {
        Layout.fillWidth: true

        ListRow {
            title: qsTr("Kodosi Browser")
            subtitle: !Models.BrowserSettings.known ? qsTr("Looking on this computer")
                : Models.BrowserSettings.getting >= 0 ? qsTr("Downloading, %1%").arg(Models.BrowserSettings.getting)
                : Models.BrowserSettings.engine.length > 0
                    ? [Models.BrowserSettings.engine].concat(Models.BrowserSettings.done["engine"] ?? []).join(" · ")
                : qsTr("Downloads when the shared browser first opens")

            KButton {
                Accessible.id: objectName
                compact: true
                visible: Models.BrowserSettings.known && Models.BrowserSettings.getting < 0
                enabled: !root.busy
                working: Models.BrowserSettings.work === "engine"
                objectName: "settings.browser.get"
                text: Models.BrowserSettings.engine.length > 0 ? qsTr("Check for updates") : qsTr("Download")

                onClicked: Models.BrowserSettings.get()
            }
        }
    }
    Timer {
        interval: 400
        repeat: true
        running: root.visible && (Models.BrowserSettings.work === "engine" || Models.BrowserSettings.getting >= 0)

        onTriggered: Models.BrowserSettings.refresh()
    }
    ListGroup {
        Layout.fillWidth: true
        footer: qsTr("Applies right away without restarting the browser.")

        SwitchRow {
            title: qsTr("Block ads and trackers")
            subtitle: qsTr("Uses EasyList and EasyPrivacy filter lists")
            enabled: root.settable
            identifier: "settings.browser.adblock"
            on: Models.BrowserSettings.adblock
            onSwitched: wanted => root.setPrivacy({ adblock: wanted })
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.BrowserSettings.excludedHosts.length > 0
        title: qsTr("Excluded sites")

        Repeater {
            model: Models.BrowserSettings.excludedHosts

            ListRow {
                id: excludedHost

                required property string modelData

                title: modelData

                KButton {
                    Accessible.id: objectName
                    compact: true
                    enabled: !root.busy
                    objectName: "settings.browser.excluded." + excludedHost.modelData
                    text: qsTr("Remove")

                    onClicked: root.setPrivacy({
                        excludedHosts: Models.BrowserSettings.excludedHosts.filter(host => host !== excludedHost.modelData) })
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        footer: qsTr("Changing these restarts Kodosi Browser and reloads its pages.")

        SwitchRow {
            title: qsTr("Form predictions from Google")
            subtitle: qsTr("Sends Google a code for each form to help fill it in")
            enabled: root.settable
            identifier: "settings.browser.formPredictions"
            on: Models.BrowserSettings.formPredictions
            onSwitched: wanted => root.setPrivacy({ formPredictions: wanted })
        }
        SwitchRow {
            title: qsTr("Cross-site cookies")
            subtitle: qsTr("Sites inside a page, like a YouTube video, recognize you")
            enabled: root.settable
            identifier: "settings.browser.crossSiteCookies"
            on: Models.BrowserSettings.crossSiteCookies
            onSwitched: wanted => root.setPrivacy({ crossSiteCookies: wanted })
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.BrowserSettings.known
        title: qsTr("Copy sign-ins")
        footer: [root.signInNotice]
            .concat(Qt.platform.os === "windows" ? [qsTr("Chrome keeps its sign-ins locked on Windows, so sign in on the canvas.")] : [])
            .join(" ")

        ListRow {
            visible: Models.BrowserSettings.sources.length === 0
            title: qsTr("No other browser on this computer")
        }
        Repeater {
            model: Models.BrowserSettings.sources

            ListRow {
                id: source

                required property string modelData

                title: modelData
                subtitle: Models.BrowserSettings.done[modelData] ?? ""

                KButton {
                    Accessible.id: objectName
                    compact: true
                    enabled: !root.busy
                    working: Models.BrowserSettings.work === source.modelData
                    objectName: "settings.browser.copy." + source.modelData
                    text: qsTr("Copy…")

                    onClicked: {
                        copyDialog.sourceName = source.modelData;
                        domain.clear();
                        copyDialog.allSites = false;
                        copyDialog.open();
                    }
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true

        ListRow {
            title: qsTr("Copied sign-ins")
            subtitle: Models.BrowserSettings.sites > 0 ? qsTr("For %n sites", "", Models.BrowserSettings.sites) : qsTr("None")

            KButton {
                Accessible.id: objectName
                compact: true
                enabled: !root.busy && Models.BrowserSettings.sites > 0
                working: Models.BrowserSettings.work === "forget"
                objectName: "settings.browser.forget"
                text: qsTr("Remove")

                onClicked: Models.BrowserSettings.forgetSignIns()
            }
        }
        ListRow {
            title: qsTr("Browsing data")
            subtitle: Models.BrowserSettings.done["clear"] ?? qsTr("Sign-ins and site data of your private sessions")

            KButton {
                Accessible.id: objectName
                compact: true
                variant: KButton.Danger
                enabled: !root.busy
                working: Models.BrowserSettings.work === "clear"
                objectName: "settings.browser.clear"
                text: qsTr("Remove all…")

                onClicked: clearConfirmation.open()
            }
        }
    }
    PlainLabel {
        Layout.fillWidth: true
        visible: Models.BrowserSettings.problem.length > 0
        text: Models.BrowserSettings.problem
        color: KodosiTheme.ink
        wrapMode: Text.WordWrap
        padding: 10
        leftPadding: 12
        background: Raised {
            radius: KodosiTheme.radiusMd
        }
    }
    KDialog {
        id: copyDialog

        property string sourceName: ""
        property bool allSites: false
        standardButtons: Dialog.Ok | Dialog.Cancel
        title: qsTr("Copy sign-ins")
        onOpened: {
            const copy = standardButton(Dialog.Ok);
            copy.text = Qt.binding(() => copyDialog.allSites ? qsTr("Copy all sites") : qsTr("Copy"));
            copy.enabled = Qt.binding(() => !root.busy && (copyDialog.allSites || domain.text.trim().length > 0));
            domain.forceActiveFocus();
        }
        onAccepted: Models.BrowserSettings.copySignIns(sourceName, domain.text, allSites)

        ColumnLayout {
            spacing: 12
            PlainLabel {
                Layout.fillWidth: true
                Layout.preferredWidth: 330
                text: copyDialog.sourceName
                elide: Text.ElideMiddle
            }
            KTextField {
                id: domain

                Layout.fillWidth: true
                enabled: !copyDialog.allSites
                placeholderText: qsTr("Exact domain (example.com)")
                objectName: "settings.browser.domain"
                Accessible.id: objectName
                Accessible.name: placeholderText
            }
            PlainLabel {
                Layout.fillWidth: true
                Layout.preferredWidth: 330
                color: KodosiTheme.inkMuted
                text: qsTr("Copying just mail.example.com excludes sign-ins for example.com.")
                wrapMode: Text.WordWrap
            }
            RowLayout {
                PlainLabel {
                    id: scopeLabel

                    Layout.fillWidth: true
                    text: qsTr("All sites")
                }
                KSwitch {
                    on: copyDialog.allSites
                    objectName: "settings.browser.allSites"
                    Accessible.id: objectName
                    Accessible.name: scopeLabel.text
                    onSwitched: wanted => copyDialog.allSites = wanted
                }
            }
            PlainLabel {
                Layout.fillWidth: true
                Layout.preferredWidth: 330
                color: KodosiTheme.inkMuted
                text: root.signInNotice
                wrapMode: Text.WordWrap
            }
        }
    }
    KDialog {
        id: clearConfirmation

        destructive: true
        standardButtons: Dialog.Ok | Dialog.Cancel
        title: qsTr("Remove all browsing data?")
        onOpened: standardButton(Dialog.Ok).text = qsTr("Remove all")

        onAccepted: Models.BrowserSettings.removeBrowsingData()

        PlainLabel {
            color: KodosiTheme.inkMuted
            text: qsTr("Sites forget you in your private sessions on this computer, and open pages reload.")
            width: 380
            wrapMode: Text.WordWrap
        }
    }
}
