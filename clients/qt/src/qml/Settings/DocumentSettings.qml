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

        on: root.viewers[name] === true
        onSwitched: wanted => Models.DesktopSettings.setViewer(name, wanted)
    }

    ListGroup {
        Layout.fillWidth: true

        Choice {
            name: "documents"
            iconName: "live-doc"
            tint: KodosiTheme.tileBlue
            title: qsTr("Document viewer")
            subtitle: ".docx"
        }
        Choice {
            visible: root.viewers.documents === true
            name: "documentPages"
            iconName: "pages"
            tint: KodosiTheme.tileTeal
            title: qsTr("Pages")
            subtitle: qsTr("Shows documents as printed pages")
        }
        Choice {
            visible: root.viewers.documents === true
            name: "darkDocuments"
            iconName: "moon"
            tint: KodosiTheme.tileGraphite
            title: qsTr("Dark pages")
            subtitle: qsTr("When Kodosi is dark")
        }
    }
    ListGroup {
        Layout.fillWidth: true

        Choice {
            name: "sheets"
            iconName: "sheet"
            tint: KodosiTheme.tileGreen
            title: qsTr("Sheet viewer")
            subtitle: ".xlsx"
        }
        Choice {
            visible: root.viewers.sheets === true
            name: "darkSheets"
            iconName: "moon"
            tint: KodosiTheme.tileGraphite
            title: qsTr("Dark sheets")
            subtitle: qsTr("When Kodosi is dark")
        }
    }
    ListGroup {
        Layout.fillWidth: true

        Choice {
            name: "presentations"
            iconName: "presentation"
            tint: KodosiTheme.tileAmber
            title: qsTr("Presentation viewer")
            subtitle: ".pptx"
        }
    }
    ListGroup {
        Layout.fillWidth: true

        Choice {
            name: "texts"
            iconName: "align"
            tint: KodosiTheme.tileGraphite
            title: qsTr("Text viewer")
            subtitle: ".txt, .json, .yaml, .toml, .xml"
        }
    }
    ListGroup {
        Layout.fillWidth: true
        footer: qsTr("Files whose viewer is off can be saved or opened in their own app.")

        Choice {
            name: "pdfs"
            iconName: "doc"
            tint: KodosiTheme.tileRed
            title: qsTr("PDF viewer")
            subtitle: ".pdf"
        }
        Choice {
            visible: root.viewers.pdfs === true
            name: "darkPdfs"
            iconName: "moon"
            tint: KodosiTheme.tileGraphite
            title: qsTr("Dark pages")
            subtitle: qsTr("When Kodosi is dark")
        }
    }
}
