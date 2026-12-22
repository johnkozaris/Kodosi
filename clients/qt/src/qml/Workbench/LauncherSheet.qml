import Kodosi 1.0
import QtQuick

KSheet {
    id: root

    signal resumeRequested
    signal started

    function openFor(projectId: string): void {
        launcher.projectId = projectId
        open()
    }

    instant: true
    padding: 24
    fill: KodosiTheme.surface
    widest: 608

    contentItem: AgentLauncher {
        id: launcher

        inSheet: true
        onCloseRequested: root.close()
        onStarted: {
            root.close()
            root.started()
        }
        onResumeRequested: {
            root.close()
            root.resumeRequested()
        }
    }
}
