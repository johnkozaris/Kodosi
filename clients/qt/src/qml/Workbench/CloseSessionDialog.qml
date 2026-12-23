import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

Question {
    property string sessionId: ""
    property string sessionName: ""

    function ask(id: string, name: string): void {
        const session = Models.Sessions.presentationForSession(id);
        if (session.away) {
            offline.ask([id], session.hostLabel || "");
            return;
        }
        sessionId = id;
        sessionName = name;
        open();
    }
    function askOffline(ids: var, host: string): void {
        offline.ask(ids, host);
    }

    destructive: true
    title: qsTr("Close %1?").arg(sessionName)
    message: qsTr("Its programs stop.")
    action: qsTr("Close")
    onAccepted: Models.SessionActions.close(sessionId)

    OfflineSessionDialog {
        id: offline
    }
}
