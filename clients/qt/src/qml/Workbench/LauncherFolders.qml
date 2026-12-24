pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

/// Picks the folder that the launcher starts in: one of the last ones, or any of its computer.
Item {
    id: root

    required property var launcher
    required property string computer
    required property string computerName
    required property string directory
    required property FolderNames names
    readonly property var places: launcher.places
    readonly property var listing: remote && !hasRecent && !launcher.listing.path ? places : launcher.listing
    readonly property bool remote: computer.length > 0
    readonly property string currentPath: remote ? listing.path || "" : ""
    readonly property bool browsing: currentPath.length > 0
    readonly property bool hasRecent: (places.recent || []).length > 0
    property string previousChild: ""

    signal picked(string path)
    signal chooseLocal()
    signal closed()

    function child(name: string): string {
        const separator = (listing.home || "").indexOf("\\") >= 0 ? "\\" : "/"
        return listing.path.endsWith(separator) ? listing.path + name : listing.path + separator + name
    }
    function recentRows(): var {
        if (remote)
            return (places.recent || []).map(path => ({ id: path, icon: "folder", title: names.name(path),
                subtitle: names.shown(path), current: path === directory }))
        const current = names.key(directory)
        const seen = new Set([names.key(names.home)])
        const rows = []
        const recent = places.recent || Identity.sessions(Models.Sessions.ids).filter(session => session.kind === "local")
            .map(session => session.workingDirectory || "")
        for (const path of [directory, Models.DesktopSettings.workingDirectory].concat(recent)) {
            const key = names.key(path)
            if (path && !seen.has(key)) {
                seen.add(key)
                rows.push({ id: path, icon: "folder", title: names.name(path), subtitle: names.tilde(path), current: key === current })
            }
        }
        if (names.home)
            rows.push({ id: names.home, icon: "folder", title: qsTr("Home"), subtitle: names.home, current: names.key(names.home) === current })
        return rows
    }

    function reset(): void {
        choices.reset()
        previousChild = ""
    }

    function up(): void {
        if (browsing && listing.parent && !launcher.openingFolder) {
            previousChild = Models.Sessions.folderName(listing.path)
            launcher.listFolders(listing.parent, true)
        }
    }

    function confirm(): void {
        if (launcher.openingFolder)
            return
        if (browsing)
            picked(listing.path)
        else if (remote)
            launcher.listFolders(places.home || "", true)
        else
            chooseLocal()
    }

    implicitWidth: 364
    implicitHeight: layout.implicitHeight

    onCurrentPathChanged: {
        if (visible)
            Qt.callLater(reset)
    }

    Shortcut {
        sequence: "Ctrl+Up"
        enabled: choices.activeFocus && root.browsing
        onActivated: root.up()
    }
    Shortcut {
        sequence: "Ctrl+Return"
        enabled: choices.activeFocus && root.browsing
        onActivated: root.confirm()
    }

    ColumnLayout {
        id: layout
        anchors.fill: parent
        spacing: 0

        RowLayout {
            visible: root.remote
            Layout.fillWidth: true
            Layout.leftMargin: 12
            Layout.rightMargin: 14
            Layout.topMargin: 8
            Layout.bottomMargin: 8
            Layout.minimumHeight: KodosiTheme.scaled(26)
            spacing: 7

            KButton {
                visible: root.browsing && root.hasRecent
                text: qsTr("Recent folders")
                variant: KButton.Ghost
                iconName: "chevron-left"
                compact: true
                onClicked: root.launcher.closeFolders()
            }
            PlainLabel {
                visible: !root.browsing
                text: qsTr("Recent folders")
                font.weight: Font.DemiBold
                color: KodosiTheme.inkMuted
            }
            Item { Layout.fillWidth: true }
            KIcon {
                name: Models.Devices.computerIcons[root.computer] || "machines"
                color: KodosiTheme.inkMuted
                size: KodosiTheme.scaled(15)
            }
            Footnote {
                text: root.computerName
                elide: Text.ElideMiddle
            }
        }
        Rectangle { visible: root.remote; Layout.fillWidth: true; implicitHeight: 1; color: KodosiTheme.hairline }
        PlainLabel {
            visible: root.remote && text.length > 0
            Layout.margins: 12
            text: root.launcher.folderError
            wraps: true
            color: KodosiTheme.danger
        }
        RowLayout {
            visible: root.browsing
            Layout.fillWidth: true
            Layout.topMargin: 12
            Layout.leftMargin: 14
            Layout.rightMargin: 14
            spacing: 10

            KIcon {
                name: "folder"
                color: KodosiTheme.inkMuted
                size: KodosiTheme.scaled(23)
            }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2

                PlainLabel {
                    Layout.fillWidth: true
                    text: root.names.name(root.listing.path || "")
                    font.pixelSize: KodosiTheme.fontHeadline
                    font.weight: Font.DemiBold
                    elide: Text.ElideMiddle
                }
                Caption {
                    Layout.fillWidth: true
                    text: root.names.shown(root.listing.path || "")
                    visible: text !== root.names.name(root.listing.path || "")
                    font.family: "monospace"
                    color: KodosiTheme.inkMuted
                    elide: Text.ElideMiddle
                }
            }
            KButton {
                visible: !!root.listing.parent
                enabled: !root.launcher.openingFolder
                Layout.maximumWidth: 134
                compact: true
                iconName: "arrow-up"
                text: root.listing.path === root.listing.home ? root.listing.parent || "" : root.names.name(root.listing.parent || "")
                Accessible.name: qsTr("Parent folder") + ", " + root.names.shown(root.listing.parent || "")
                tip: root.listing.parent || ""
                onClicked: root.up()
            }
        }

        Spinner {
            visible: root.remote && !root.places.home && !root.browsing && !root.launcher.folderError
            Layout.alignment: Qt.AlignHCenter
            Layout.margins: 12
            size: 16
        }
        PickerList {
            id: choices

            visible: root.browsing || rows.length > 0
            onVisibleChanged: {
                if (visible)
                    Qt.callLater(root.reset)
            }
            listWidth: root.width
            Layout.fillWidth: true
            subfolders: root.browsing
            initialHighlight: root.previousChild
            rows: root.browsing ? root.listing.folders.map(name => ({ id: name, title: name })) : root.recentRows()
            onPicked: id => {
                if (root.launcher.openingFolder)
                    return
                if (root.browsing)
                    root.launcher.listFolders(root.child(id), true)
                else
                    root.picked(id)
            }
            onClosed: root.closed()
        }
        Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: KodosiTheme.hairline }
        RowLayout {
            Layout.fillWidth: true
            Layout.margins: 12
            spacing: 8

            Item { Layout.fillWidth: true }
            KButton {
                Layout.maximumWidth: 234
                text: root.browsing ? qsTr("Use %1").arg(root.names.name(root.listing.path)) : qsTr("Choose a folder…")
                iconName: root.browsing ? "check" : ""
                variant: root.browsing ? KButton.Primary : KButton.Secondary
                working: root.launcher.openingFolder
                enabled: !working && (!root.remote || !!root.places.home || !!root.launcher.folderError)
                tip: root.browsing ? root.listing.path || "" : ""
                onClicked: root.confirm()
            }
        }
    }
}
