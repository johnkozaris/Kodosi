pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    readonly property var viewers: Models.DesktopSettings.viewers

    spacing: 18

    component Choice: SwitchRow {
        required property string name

        identifier: "settings.documents." + name
        on: root.viewers[name] === true
        onSwitched: wanted => Models.DesktopSettings.setViewer(name, wanted)
    }

    ListGroup {
        Layout.fillWidth: true

        Choice {
            name: "documents"
            title: qsTr("Document viewer")
            subtitle: ".docx"
        }
        Choice {
            visible: root.viewers.documents === true
            name: "documentPages"
            title: qsTr("Pages")
            subtitle: qsTr("Shows documents as printed pages")
        }
        Choice {
            visible: root.viewers.documents === true
            name: "darkDocuments"
            title: qsTr("Dark pages")
            subtitle: qsTr("When Kodosi is dark")
        }
    }
    ListGroup {
        Layout.fillWidth: true

        Choice {
            name: "sheets"
            title: qsTr("Sheet viewer")
            subtitle: ".xlsx"
        }
        Choice {
            visible: root.viewers.sheets === true
            name: "darkSheets"
            title: qsTr("Dark sheets")
            subtitle: qsTr("When Kodosi is dark")
        }
    }
    ListGroup {
        Layout.fillWidth: true

        Choice {
            name: "presentations"
            title: qsTr("Presentation viewer")
            subtitle: ".pptx"
        }
    }
    ListGroup {
        Layout.fillWidth: true

        Choice {
            name: "texts"
            title: qsTr("Text viewer")
            subtitle: ".txt, .json, .yaml, .toml, .xml"
        }
    }
    ListGroup {
        Layout.fillWidth: true
        footer: qsTr("Files whose viewer is off can be saved or opened in their own app.")

        Choice {
            name: "pdfs"
            title: qsTr("PDF viewer")
            subtitle: ".pdf"
        }
        Choice {
            visible: root.viewers.pdfs === true
            name: "darkPdfs"
            title: qsTr("Dark pages")
            subtitle: qsTr("When Kodosi is dark")
        }
    }
    PlainLabel {
        Layout.fillWidth: true
        visible: text.length > 0
        color: KodosiTheme.danger
        font.pixelSize: KodosiTheme.fontFootnote
        text: Models.DesktopSettings.settingsError
        wrapMode: Text.WordWrap
    }
}
