pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// The plan limits of all accounts of all agents.
KMenu {
    id: root

    readonly property var sections: Models.Launcher.usageSections
    property double now: Date.now()

    signal startRequested(string agent, string account)

    title: qsTr("Usage")
    width: 308
    available: Models.Launcher.usageAvailable
    onAboutToShow: now = Date.now()
    Timer {
        running: root.visible
        interval: 60000
        repeat: true
        onTriggered: root.now = Date.now()
    }
    mark: Component {
        UsageRing {
            width: 14
            height: 14
            limit: Models.Launcher.usageNearest ?? null
            loading: Models.Launcher.loadingUsage
            lineWidth: 1.75
        }
    }

    Column {
        width: root.availableWidth
        Accessible.role: Accessible.Grouping
        Accessible.name: qsTr("Usage")

        Footnote {
            visible: root.sections.length === 0
            leftPadding: 8
            height: 30
            verticalAlignment: Text.AlignVCenter
            text: qsTr("No plan limits to show")
            color: KodosiTheme.inkFaint
        }
        Repeater {
            model: root.sections

            UsageSection {
                width: parent.width
                now: root.now
                onStartRequested: account => root.startRequested(modelData.agent, account)
            }
        }
    }
}
