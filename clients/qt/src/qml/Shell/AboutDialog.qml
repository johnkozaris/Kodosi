import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

KDialog {
    standardButtons: Dialog.Close

    ColumnLayout {
        implicitWidth: 300
        spacing: 10

        Wordmark {
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: 18
            size: 30
        }
        Footnote {
            Layout.alignment: Qt.AlignHCenter
            Layout.bottomMargin: 6
            text: qsTr("Version %1").arg(Qt.application.version)
        }
    }
}
