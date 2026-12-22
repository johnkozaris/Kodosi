pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    property string chosen: ""
    readonly property var catalog: Models.Launcher.agents
    readonly property var providers: AgentOptions.historyProviders.map(entry => entry.value)
    readonly property var agents: catalog.length === 0 ? providers
        : catalog.filter(entry => entry.installed || providers.includes(entry.agent)).map(entry => entry.agent)
    readonly property string agent: {
        if (agents.indexOf(chosen) >= 0)
            return chosen
        const installed = catalog.filter(entry => entry.installed).map(entry => entry.agent)
        const current = Models.Launcher.choice.agent || ""
        return installed.indexOf(current) >= 0 ? current : installed[0] || agents[0] || "claude"
    }
    readonly property var info: catalog.find(entry => entry.agent === agent) || null
    readonly property string directory: Models.DesktopSettings.effectiveWorkingDirectory
    readonly property var inspection: visible && providers.includes(agent)
        ? { provider: agent, directory: directory } : null
    readonly property var installation: Models.ProviderFiles.installation
    readonly property var files: installation.files || []

    spacing: 18
    Component.onCompleted: if (visible) Models.Launcher.refresh(false)
    Component.onDestruction: if (inspection) Models.ProviderFiles.reset()
    onVisibleChanged: if (visible) Models.Launcher.refresh(false)
    onInspectionChanged: {
        if (inspection)
            Models.ProviderFiles.inspect(inspection.provider, inspection.directory);
        else
            Models.ProviderFiles.reset();
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: 12

        AgentMark {
            program: root.agent
            size: 40
            asleep: root.info !== null && !root.info.installed
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2
            PlainLabel { text: Models.DesktopSettings.agentLabel(root.agent); font.pixelSize: KodosiTheme.fontHeadline; font.weight: Font.DemiBold }
            ShimmerText {
                Layout.fillWidth: true
                visible: root.inspection !== null
                text: Models.ProviderFiles.busy ? qsTr("Looking") : root.installation.executable || root.installation.message || ""
                active: Models.ProviderFiles.busy
                color: KodosiTheme.inkMuted
                font.pixelSize: KodosiTheme.fontFootnote
                elide: Text.ElideMiddle
            }
        }
        SegmentedPill {
            compact: true
            identifier: "settings.agents"
            options: root.agents.map(entry => ({ value: entry, label: Models.DesktopSettings.agentLabel(entry) }))
            currentValue: root.agent
            onActivated: value => root.chosen = value
        }
    }
    AgentDefaults {
        Layout.fillWidth: true
        visible: root.info !== null && root.info.installed === true
        info: root.info
    }
    ListGroup {
        Layout.fillWidth: true
        visible: root.inspection !== null && root.files.length > 0
        footer: qsTr("Kodosi opens these files. It does not change them.")

        Repeater {
            model: root.files

            delegate: ListRow {
                id: fileRow

                required property var modelData

                title: fileRow.modelData.label
                subtitle: fileRow.modelData.path

                Tag { visible: !fileRow.modelData.exists; text: qsTr("Not made yet") }
                KButton {
                    Accessible.id: objectName
                    compact: true
                    visible: fileRow.modelData.exists
                    objectName: "panel.settingsView.open" + "." + fileRow.modelData.label
                    text: qsTr("Open")

                    onClicked: Models.DesktopFiles.openPath(fileRow.modelData.path)
                }
            }
        }
    }
    PlainLabel {
        Layout.fillWidth: true
        color: KodosiTheme.danger
        font.pixelSize: KodosiTheme.fontFootnote
        text: Models.ProviderFiles.error
        visible: root.inspection !== null && Models.ProviderFiles.error.length > 0
        wrapMode: Text.WordWrap
    }
}
