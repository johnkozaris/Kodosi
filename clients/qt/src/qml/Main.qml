pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQml
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Shapes
import Kodosi.Models 1.0 as Models

ApplicationWindow {
    id: window

    readonly property bool modalOpen: Models.DesktopState.modalOpen || Models.DesktopFiles.busy
    readonly property string notice: Models.AppState.error || Models.DesktopState.lastError || Models.DesktopFiles.errorMessage
    readonly property bool updateNotice: Models.ApplicationLifecycle.updateInstalled && !updateNoticeDismissed
    property bool updateNoticeDismissed: false
    readonly property string updateText: Qt.platform.os === "windows" && Models.ApplicationLifecycle.hostForeground
        ? qsTr("Kodosi was updated. Stop the kodosi host command, then restart Kodosi.")
        : qsTr("Kodosi was updated. Restart it to use the new version.")
    readonly property bool drawsTitleBar: Qt.platform.os === "windows"
    readonly property bool accountReady: Models.Account.signedIn && Models.Devices.localDeviceEnrolled
    readonly property string deviceNotice: {
        if (!Models.Account.signedIn
            || (Models.DesktopState.activeView === Models.DesktopState.Settings && (settingsLoader.item as SettingsView)?.section === 3))
            return "";
        if (accountReady) {
            const reset = Models.Devices.waitingReset;
            if (reset.resetId !== undefined)
                return qsTr("%1 asked to start fresh. Stop it unless you asked for it.").arg(reset.deviceLabel);
            const requests = Models.Devices.waitingRequests;
            if (requests.length === 1)
                return qsTr("%1 wants to use your account.").arg(requests[0].deviceLabel);
            return requests.length > 1 ? qsTr("%1 devices want to use your account.").arg(requests.length) : "";
        }
        if (Models.Devices.approvalNoticeDismissed)
            return "";
        return Models.Devices.approvalCode.length > 0
            ? qsTr("This computer waits for approval from another of your devices.")
            : qsTr("This computer needs approval before it can share.");
    }

    function clearNotice(): void {
        Models.AppState.clearError();
        Models.DesktopState.clearError();
        Models.DesktopFiles.clearError();
    }
    function openLauncher(projectId: string): void {
        const stage = stageLoader.item as SessionStage;
        if (!projectId && Models.DesktopState.activeView === Models.DesktopState.Sessions && !views.dosiCanvas && stage && stage.focusLauncher())
            return;
        window.launcherSheet().openFor(projectId);
    }
    function sessionDetails(): SessionDetails {
        detailsLoader.active = true;
        return detailsLoader.item as SessionDetails;
    }
    function shareSheet(): ShareSheet {
        shareLoader.active = true;
        return shareLoader.item as ShareSheet;
    }
    function historyView(): HistoryView {
        historyLoader.active = true;
        return historyLoader.item as HistoryView;
    }
    function machinesSheet(): MachinesSheet {
        machinesLoader.active = true;
        return machinesLoader.item as MachinesSheet;
    }
    function launcherSheet(): LauncherSheet {
        launcherLoader.active = true;
        return launcherLoader.item as LauncherSheet;
    }
    function commandPalette(): CommandPalette {
        paletteLoader.active = true;
        return paletteLoader.item as CommandPalette;
    }
    function aboutDialog(): AboutDialog {
        aboutLoader.active = true;
        return aboutLoader.item as AboutDialog;
    }
    function signInSheet(): SignInSheet {
        signInLoader.active = true;
        return signInLoader.item as SignInSheet;
    }
    function quitDialog(): QuitDialog {
        quitLoader.active = true;
        return quitLoader.item as QuitDialog;
    }
    function keepRunningQuestion(): KeepRunningQuestion {
        keepRunningLoader.active = true;
        return keepRunningLoader.item as KeepRunningQuestion;
    }
    function projectsView(): ProjectsView {
        projectsLoader.active = true;
        return projectsLoader.item as ProjectsView;
    }
    function settingsView(): SettingsView {
        settingsLoader.active = true;
        return settingsLoader.item as SettingsView;
    }
    function showDevices(): void {
        Models.DesktopState.activeView = Models.DesktopState.Settings;
        window.settingsView().showDevices(false);
    }
    function showDosiSettings(): void {
        Models.DesktopState.activeView = Models.DesktopState.Settings;
        window.settingsView().section = 4;
    }
    function openNewProject(): void {
        window.projectsView().openCreate();
    }
    function openTerminalBeside(direction: string): void {
        const id = Models.SessionTiling.neighbor(Models.DesktopState.selectedSessionId, direction);
        if (id.length > 0)
            Models.SessionActions.activate(id);
    }
    function openNumberedTerminal(number: int): void {
        const staged = Models.DesktopState.stagedSessionIds;
        Models.SessionActions.activate(staged[number === 9 ? staged.length - 1 : Math.min(number, staged.length) - 1]);
    }
    function selectAdjacentSession(offset: int): void {
        Models.DesktopState.selectAdjacentSession(offset);
        (stageLoader.item as SessionStage)?.scheduleTerminalFocus();
    }
    function comeToFront(): void {
        if (!window.active)
            Models.DesktopState.bringToFront();
    }
    /// Dosi takes Find while the keyboard is in its panel or no session is in front. Otherwise the chat of that session does.
    function findsInDosi(): bool {
        const desktop = Models.DesktopState;
        return desktop.dosiOpen && desktop.sidebarOpen && Models.Dosi.rows.length > 0
            && (desktop.dosiTakesKeys || Models.AppState.frontSessionId().length === 0);
    }
    /// Whether a command of Models.Shortcuts can run now.
    function canPerform(command: string): bool {
        const desktop = Models.DesktopState;
        const stage = desktop.activeView === Models.DesktopState.Sessions && !views.dosiCanvas;
        const selected = stage && desktop.selectedSessionId.length > 0;
        const front = Models.AppState.frontSessionId();
        switch (command) {
        case "close":
            return selected || views.dosiCanvas;
        case "minimize":
        case "zoom":
        case "details":
        case "leftTerminal":
        case "rightTerminal":
        case "upTerminal":
        case "downTerminal":
            return selected;
        case "previousTerminal":
        case "nextTerminal":
        case "numberedTerminal":
            return stage && desktop.stagedSessionIds.length > 0;
        case "layout":
            return stage;
        case "share":
        case "canvas":
        case "canvasFiles":
            return front.length > 0;
        case "canvasBrowser":
            return Models.Sessions.presentationForSession(front).canControl === true;
        case "face":
            return Models.Sessions.presentationForSession(front).canSwitchFace === true;
        case "findInChat":
            return front.length > 0 || window.findsInDosi();
        case "newProject":
            return window.accountReady;
        case "dosi":
            return desktop.dosiOn;
        case "stopDosi":
            return Models.Dosi.busy && desktop.dosiOpen && desktop.sidebarOpen;
        case "notes":
            return notes.offered;
        default:
            return true;
        }
    }
    /// Runs a command of Models.Shortcuts. The digit is for "Session 1 to 9".
    function perform(command: string, number: int): void {
        const desktop = Models.DesktopState;
        const front = Models.AppState.frontSessionId();
        switch (command) {
        case "newTerminal":
            window.openLauncher("");
            break;
        case "sameAgent":
            Models.SessionActions.createSameAgent();
            break;
        case "quickTerminal":
            Models.SessionActions.createQuick();
            break;
        case "resume":
            window.historyView().openModal();
            break;
        case "close":
            if (views.dosiCanvas)
                desktop.dosiCanvasShown = false;
            else
                closeConfirmation.ask(desktop.selectedSessionId, Models.Sessions.presentationForSession(desktop.selectedSessionId).name || "");
            break;
        case "minimize":
            Models.SessionActions.minimize(desktop.selectedSessionId);
            break;
        case "zoom":
            desktop.toggleFocusForSelectedSession();
            break;
        case "details":
            window.sessionDetails().openSession(desktop.selectedSessionId);
            break;
        case "share":
            if (Models.Sessions.presentationForSession(front).isOwner === true)
                window.shareSheet().openSession(front);
            else
                window.sessionDetails().openSession(front);
            break;
        case "findInChat":
            if (window.findsInDosi())
                desktop.dosiFindRequested();
            else
                desktop.findRequested(front);
            break;
        case "face":
            Models.SessionActions.pickFace(front, Models.Sessions.presentationForSession(front).shownFace === "chat" ? "terminal" : "chat");
            break;
        case "canvas":
            if (Models.AppState.canvasOpen(front))
                Models.AppState.closeCanvas(front);
            else
                Models.AppState.openCanvas(front);
            break;
        case "canvasFiles":
            Models.AppState.openCanvas(front, "files");
            break;
        case "canvasBrowser":
            Models.Canvas.openBrowser(front);
            Models.AppState.openCanvas(front, "browser");
            break;
        case "previousTerminal":
            window.selectAdjacentSession(-1);
            break;
        case "nextTerminal":
            window.selectAdjacentSession(1);
            break;
        case "leftTerminal":
        case "rightTerminal":
        case "upTerminal":
        case "downTerminal":
            window.openTerminalBeside(command.slice(0, -"Terminal".length));
            break;
        case "numberedTerminal":
            window.openNumberedTerminal(number);
            break;
        case "layout":
            desktop.setStageLayoutMode(desktop.stageLayoutMode === Models.DesktopState.Focus ? Models.DesktopState.Grid : Models.DesktopState.Focus);
            break;
        case "goTo":
            window.commandPalette().open();
            break;
        case "newProject":
            window.openNewProject();
            break;
        case "sidebar":
            desktop.sidebarOpen = !desktop.sidebarOpen;
            break;
        case "dosi":
            if (Models.Dosi.state === "unavailable")
                window.showDosiSettings();
            else
                desktop.toggleDosi();
            break;
        case "stopDosi":
            Models.Dosi.stop();
            break;
        case "notes":
            notes.open();
            break;
        case "machines":
            window.machinesSheet().openAt("");
            break;
        case "friends":
            desktop.activeView = Models.DesktopState.People;
            break;
        case "settings":
            desktop.activeView = Models.DesktopState.Settings;
            break;
        case "fullScreen":
            window.visibility = window.visibility === Window.FullScreen ? Window.Windowed : Window.FullScreen;
            break;
        }
    }

    color: KodosiTheme.ground
    flags: drawsTitleBar
        ? Qt.Window | Qt.ExpandedClientAreaHint | Qt.NoTitleBarBackgroundHint | Qt.CustomizeWindowHint
        : Qt.Window
    height: 820
    objectName: "window.main"
    title: qsTr("Kodosi")
    topPadding: 0
    visible: true
    width: 1280

    onClosing: close => {
        close.accepted = false;
        if (Models.Tray.available && !Models.DesktopSettings.keepRunningChosen
                && !Models.ApplicationLifecycle.hostForeground
                && Models.Sessions.sessions.some(session => session.kind === "local")) {
            window.keepRunningQuestion().open();
        } else if (Models.DesktopSettings.keepRunning) {
            window.hide();
        } else {
            window.quitDialog().request(false);
        }
    }

    Connections {
        function onNotesRequested() {
            notes.open();
        }
        function onStopControlRequested() {
            const session = Models.Canvas.controlledSession;
            if (session)
                Models.Canvas.desktopIntent(session, { "do": "stop", run: Models.Canvas.desktopWindows[session].run });
        }
        function onQuitRequested() {
            window.quitDialog().request(false);
        }

        target: Models.Tray
    }
    Binding {
        target: Models.Tray
        property: "notesOffered"
        value: notes.offered
    }
    Binding {
        target: Models.Tray
        property: "controlling"
        value: Models.Canvas.controlledSession !== ""
    }
    Connections {
        function onRestartOffered() {
            window.quitDialog().request(true);
        }

        target: Models.ApplicationLifecycle
    }
    Loader {
        id: quitLoader
        active: false
        sourceComponent: QuitDialog {
            objectName: "window.quit"

            onAboutToShow: Models.DesktopState.bringToFront()
        }
    }
    Loader {
        id: keepRunningLoader
        active: false
        sourceComponent: KeepRunningQuestion {
            onKept: window.hide()
        }
    }

    Binding {
        target: KodosiTheme
        property: "shown"
        value: window.visible && window.visibility !== Window.Minimized
    }

    Item {
        visible: window.drawsTitleBar
        anchors.left: parent.left
        anchors.right: parent.right
        height: KodosiTheme.titleBarHeight

        DragHandler {
            target: null
            onActiveChanged: if (active) window.startSystemMove()
        }
        TapHandler {
            onDoubleTapped: window.visibility === Window.Maximized ? window.showNormal() : window.showMaximized()
        }
    }
    Models.AccessibilityScope {
        anchors.fill: parent
        enabled: !window.modalOpen
        suppressed: window.modalOpen

        Shape {
            id: glow

            readonly property real reach: 560

            width: Math.min(parent.width, light.centerX + reach)
            height: Math.min(parent.height, light.centerY + reach)
            preferredRendererType: Shape.CurveRenderer

            ShapePath {
                strokeColor: "transparent"
                strokeWidth: 0
                fillGradient: RadialGradient {
                    id: light

                    centerX: 70
                    centerY: 10
                    focalX: centerX
                    focalY: centerY
                    centerRadius: glow.reach
                    GradientStop { position: 0; color: KodosiTheme.alpha(KodosiTheme.accent, KodosiTheme.isDark ? 0.11 : 0.14) }
                    GradientStop { position: 1; color: KodosiTheme.alpha(KodosiTheme.accent, 0) }
                }
                PathRectangle { width: glow.width; height: glow.height }
            }
        }
        RowLayout {
            anchors.fill: parent
            spacing: 0

            Sidebar {
                Layout.fillHeight: true
                Layout.preferredWidth: implicitWidth
                titleBar: window.drawsTitleBar
                notesOffered: notes.offered

                onDetailsRequested: sessionId => window.sessionDetails().openSession(sessionId)
                onShareRequested: sessionId => window.shareSheet().openSession(sessionId)
                onNewTerminalRequested: window.openLauncher("")
                onResumeRequested: window.historyView().openModal()
                onPaletteRequested: window.commandPalette().open()
                onNewProjectRequested: window.openNewProject()
                onDosiSettingsRequested: window.showDosiSettings()
                onAccountSettingsRequested: {
                    Models.DesktopState.activeView = Models.DesktopState.Settings
                    if (Models.Devices.requests.length > 0)
                        window.settingsView().showDevices(true)
                    else
                        window.settingsView().section = 2
                }
                onAboutRequested: window.aboutDialog().open()
                onNotesRequested: notes.open()
                onMachinesRequested: computer => window.machinesSheet().openAt(computer)
            }
            Item {
                Layout.fillHeight: true
                Layout.fillWidth: true
                Layout.topMargin: window.drawsTitleBar ? KodosiTheme.titleBarHeight : KodosiTheme.frameInset
                Layout.bottomMargin: KodosiTheme.frameInset
                Layout.rightMargin: KodosiTheme.frameInset

                Raised {
                    anchors.fill: parent
                    radius: KodosiTheme.radiusXl
                    fill: KodosiTheme.surface
                    solid: true
                }
                StackLayout {
                    id: views

                    readonly property bool dosiCanvas: Models.DesktopState.dosiCanvasShown && Models.DesktopState.dosiOpen
                        && Models.DesktopState.sidebarOpen && !!Models.Dosi.canvas.id

                    anchors.fill: parent
                    anchors.margins: 1
                    currentIndex: dosiCanvas ? 4 : Models.DesktopState.activeView

                    Loader {
                        id: stageLoader
                        readonly property bool current: Models.DesktopState.activeView === Models.DesktopState.Sessions
                        active: false
                        onCurrentChanged: if (current) active = true
                        Component.onCompleted: if (current) active = true
                        sourceComponent: SessionStage {
                            interactionEnabled: !window.modalOpen && Models.DesktopState.activeView === Models.DesktopState.Sessions && !views.dosiCanvas
                            onInspectSessionRequested: id => window.sessionDetails().openSession(id)
                            onResumeRequested: window.historyView().openModal()
                            onShareSessionRequested: id => window.shareSheet().openSession(id)
                            onDevicesRequested: window.showDevices()
                        }
                    }
                    Loader {
                        id: projectsLoader
                        readonly property bool current: Models.DesktopState.activeView === Models.DesktopState.Projects
                        active: false
                        onCurrentChanged: if (current) active = true
                        Component.onCompleted: if (current) active = true
                        sourceComponent: ProjectsView {
                            onNewTerminalRequested: projectId => window.openLauncher(projectId)
                            onInspectSessionRequested: id => window.sessionDetails().openSession(id)
                            onShareSessionRequested: id => window.shareSheet().openSession(id)
                            onDevicesRequested: window.showDevices()
                        }
                    }
                    Loader {
                        readonly property bool current: Models.DesktopState.activeView === Models.DesktopState.People
                        active: false
                        onCurrentChanged: if (current) active = true
                        Component.onCompleted: if (current) active = true
                        sourceComponent: PeopleView {}
                    }
                    Loader {
                        id: settingsLoader
                        readonly property bool current: Models.DesktopState.activeView === Models.DesktopState.Settings
                        active: false
                        onCurrentChanged: if (current) active = true
                        Component.onCompleted: if (current) active = true
                        sourceComponent: SettingsView {}
                    }
                    Loader {
                        active: views.dosiCanvas
                        sourceComponent: DosiCanvas {}
                    }
                }
                NoticePill {
                    id: appNotice
                    readonly property bool shown: window.updateNotice || window.notice.length > 0

                    anchors.horizontalCenter: parent.horizontalCenter
                    anchors.top: parent.top
                    anchors.topMargin: shown ? 10 : -height
                    width: Math.min(implicitWidth, parent.width - 80)
                    height: implicitHeight
                    opacity: shown ? 1 : 0
                    visible: opacity > 0
                    identifier: "window.error"
                    text: window.updateNotice ? window.updateText : window.notice
                    actionText: window.updateNotice ? qsTr("Restart") : ""

                    Behavior on anchors.topMargin { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
                    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }

                    onActionClicked: window.quitDialog().request(true)
                    onDismissed: {
                        if (window.updateNotice) {
                            window.updateNoticeDismissed = true;
                            return;
                        }
                        window.clearNotice();
                    }

                    Timer {
                        id: noticeDismissTimer
                        interval: 8000
                        running: !window.updateNotice && window.notice.length > 0
                        onTriggered: window.clearNotice()
                    }
                    Connections {
                        target: window
                        function onNoticeChanged(): void {
                            if (!window.updateNotice && window.notice.length > 0)
                                noticeDismissTimer.restart();
                        }
                    }
                    Connections {
                        target: Models.DesktopState
                        function onActiveViewChanged(): void { window.clearNotice(); }
                        function onSelectedSessionIdChanged(): void { window.clearNotice(); }
                    }
                }
                NoticePill {
                    readonly property bool shown: window.deviceNotice.length > 0 && !appNotice.shown

                    anchors.horizontalCenter: parent.horizontalCenter
                    anchors.top: parent.top
                    anchors.topMargin: shown ? 10 : -height
                    width: Math.min(implicitWidth, parent.width - 80)
                    height: implicitHeight
                    opacity: shown ? 1 : 0
                    visible: opacity > 0
                    identifier: "window.devices"
                    sign: ({ sign: "hand", asks: true, signLabel: qsTr("Needs your approval") })
                    text: window.deviceNotice
                    actionText: window.accountReady ? (Models.Devices.waitingReset.resetId !== undefined ? qsTr("Review…") : qsTr("Approve…"))
                        : Models.Devices.approvalCode.length > 0 ? qsTr("Show code") : qsTr("Open Settings")

                    Behavior on anchors.topMargin { NumberAnimation { duration: KodosiTheme.motionSpring; easing.type: Easing.OutBack; easing.overshoot: KodosiTheme.overshoot } }
                    Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }

                    onActionClicked: {
                        Models.DesktopState.activeView = Models.DesktopState.Settings;
                        window.settingsView().showDevices(window.accountReady);
                    }
                    onDismissed: {
                        if (window.accountReady)
                            Models.Devices.dismissRequests();
                        else
                            Models.Devices.dismissApprovalNotice();
                    }
                }
            }
        }
    }
    WindowControls {
        visible: window.drawsTitleBar
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.topMargin: (KodosiTheme.titleBarHeight - height) / 2
        anchors.rightMargin: KodosiTheme.frameInset
    }
    Component {
        id: tipBackground
        Raised { radius: KodosiTheme.radiusSm; fill: KodosiTheme.lifted; elevation: 2 }
    }
    Component {
        id: tipContent
        PlainLabel { font.pixelSize: KodosiTheme.fontCaption; font.weight: Font.Medium }
    }
    Component {
        id: tipEnter
        Transition {
            NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Tip.warm ? 0 : KodosiTheme.motionHover; easing.type: Easing.BezierSpline; easing.bezierCurve: KodosiTheme.outCurve }
            NumberAnimation { property: "scale"; from: 0.96; to: 1; duration: Tip.warm ? 0 : KodosiTheme.motionHover; easing.type: Easing.BezierSpline; easing.bezierCurve: KodosiTheme.outCurve }
        }
    }
    Timer {
        id: tipCool
        interval: 600
        onTriggered: Tip.warm = false
    }
    Connections {
        function onOpened() {
            tipCool.stop();
            Tip.warm = true;
        }
        function onClosed() {
            tipCool.restart();
        }

        target: glow.ToolTip.toolTip
    }
    Component.onCompleted: {
        const tip = glow.ToolTip.toolTip;
        tip.padding = 7;
        const surface = tipBackground.createObject(glow) as Raised;
        const label = tipContent.createObject(glow) as PlainLabel;
        surface.parent = null;
        label.parent = null;
        label.text = Qt.binding(() => tip.text);
        tip.background = surface;
        tip.contentItem = label;
        tip.enter = tipEnter.createObject(glow);
        tip.exit = null;
    }
    Connections {
        function onSignInPageReady(page: string) {
            Models.DesktopFiles.openWebUrl(page);
        }
        function onBrowserAnswered() {
            Models.DesktopState.bringToFront();
        }

        target: Models.Account
    }
    Connections {
        function onActivated(sessionId: string) {
            const currentStage = stageLoader.item as SessionStage;
            if (currentStage) currentStage.scheduleTerminalFocus();
        }

        target: Models.SessionActions
    }
    Item {
        id: documentParking

        visible: false
        Component.onCompleted: DocumentViews.parking = documentParking
    }
    Connections {
        target: Models.CanvasDocuments
        function onResetAll() {
            DocumentViews.closeAll()
        }
    }
    Loader {
        id: detailsLoader
        active: false
        sourceComponent: SessionDetails {
            onShareRequested: sessionId => window.shareSheet().openSession(sessionId)
        }
    }
    Loader {
        id: shareLoader
        active: false
        sourceComponent: ShareSheet {}
    }
    Loader {
        id: historyLoader
        active: false
        sourceComponent: HistoryView {}
    }
    Loader {
        id: machinesLoader
        active: false
        sourceComponent: MachinesSheet {}
    }
    Loader {
        id: launcherLoader
        active: false
        sourceComponent: LauncherSheet {
            onResumeRequested: window.historyView().openModal()
        }
    }
    Timer {
        interval: 1000
        running: true

        onTriggered: launcherLoader.active = true
    }
    Loader {
        id: paletteLoader
        active: false
        sourceComponent: CommandPalette {
            offers: command => window.canPerform(command)
            onCommandRequested: command => window.perform(command, 0)
        }
    }
    Loader {
        id: aboutLoader
        active: false
        sourceComponent: AboutDialog {}
    }
    Loader {
        id: signInLoader
        active: false
        sourceComponent: SignInSheet {}
    }
    Connections {
        function onSignInRequested() {
            window.signInSheet().open();
        }

        target: Models.DesktopState
    }
    StartupOverlay {}
    SharingApprovalDialog {}
    NotesWindow {
        id: notes
        onNewSessionRequested: {
            window.comeToFront();
            if (!window.modalOpen)
                window.openLauncher("");
        }
    }
    Instantiator {
        model: Models.Shortcuts.bindings

        Shortcut {
            required property var modelData

            autoRepeat: modelData.repeats
            context: modelData.everywhere ? Qt.ApplicationShortcut : Qt.WindowShortcut
            enabled: !window.modalOpen
            sequences: modelData.sequences

            onActivated: {
                if (!window.canPerform(modelData.action))
                    return;
                if (modelData.everywhere)
                    window.comeToFront();
                window.perform(modelData.action, modelData.number);
            }
        }
    }
    CloseSessionDialog {
        id: closeConfirmation
        objectName: "window.closeConfirmation"
    }
}
