pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

KIconButton {
    id: root

    required property bool local
    required property string computer
    required property var downloads
    property string noticeId: ""
    readonly property var download: noticeId ? downloads.find(file => file.id === noticeId) || null : null
    readonly property bool pending: !!download && !open

    glyph: "download"
    size: 26
    visible: root.downloads.length > 0
    Accessible.name: qsTr("Downloads")
    open: history.opened
    onClicked: history.toggle()
    onOpenChanged: if (open) noticeId = ""

    KeyPopup {
        id: history
        trailing: true
        sourceComponent: KPopover {
            width: 332
            padding: 14
            contentItem: ColumnLayout {
                spacing: 10
                RowLayout {
                    Layout.fillWidth: true
                    PlainLabel { text: qsTr("Downloads"); font.weight: Font.DemiBold }
                    Footnote {
                        Layout.fillWidth: true
                        visible: !root.local
                        text: root.computer
                        elide: Text.ElideMiddle
                    }
                }
                ListView {
                    Layout.fillWidth: true
                    Layout.preferredHeight: Math.min(contentHeight, 300)
                    clip: true
                    spacing: 12
                    model: root.downloads.slice().reverse()
                    ScrollBar.vertical: KScrollBar {}

                    delegate: DownloadLine {
                        required property var modelData

                        width: ListView.view.width - 10
                        file: modelData
                        onActed: history.close()
                    }
                }
            }
        }
    }

    readonly property Component notice: Pane {
        padding: 10
        background: Raised { radius: KodosiTheme.radiusLg; fill: KodosiTheme.lifted }
        contentItem: RowLayout {
            DownloadLine {
                Layout.fillWidth: true
                file: root.download
                announcement: true
                onActed: root.noticeId = ""
            }
            KIconButton {
                glyph: "close"
                size: 22
                Accessible.name: qsTr("Dismiss")
                onClicked: root.noticeId = ""
            }
        }
    }

    component DownloadLine: ColumnLayout {
        id: line

        required property var file
        property bool announcement: false
        readonly property string name: file.done && file.path ? file.path.split(/[\\/]/).pop() : file.name
        readonly property bool here: root.local && file.done && !!file.path
        signal acted()

        spacing: 4
        RowLayout {
            Layout.fillWidth: true
            spacing: 7

            KIcon { visible: line.announcement && line.file.done; name: "check"; size: 12; color: KodosiTheme.ready }
            Footnote {
                Layout.fillWidth: true
                elide: Text.ElideMiddle
                text: !line.announcement ? line.name
                    : !line.file.done ? qsTr("Downloading %1").arg(line.name)
                    : root.local ? qsTr("Downloaded %1").arg(line.name)
                    : qsTr("Downloaded %1 on %2").arg(line.name).arg(root.computer)
                color: KodosiTheme.ink
            }
            Spinner { visible: !line.file.done }
        }
        RowLayout {
            visible: line.here
            KButton {
                text: qsTr("Open")
                compact: true
                onClicked: if (line.here && Models.DesktopFiles.openPath(line.file.path)) line.acted()
            }
            KButton {
                text: qsTr("Show in folder")
                compact: true
                onClicked: {
                    if (line.here)
                        Models.DesktopFiles.showInFolder(line.file.path);
                    line.acted();
                }
            }
        }
    }
}
