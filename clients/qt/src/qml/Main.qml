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
    readonly property string notice: Models.AppState.error
    readonly property bool updateNotice: Models.ApplicationLifecycle.updateInstalled && !updateNoticeDismissed
    property bool updateNoticeDismissed: false
    readonly property string updateText: Qt.platform.os === "windows" && Models.ApplicationLifecycle.hostForeground
        ? qsTr("Kodosi was updated. Stop the kodosi host command, then restart Kodosi.")
        : qsTr("Kodosi was updated. Restart it to use the new version.")
    readonly property bool drawsTitleBar: Qt.platform.os === "windows"
    readonly property bool accountReady: Models.Account.signedIn && Models.Devices.localDeviceEnrolled
    readonly property string deviceNotice: {
        if (!Models.Account.signedIn
            || (Models.DesktopState.activeView === Models.DesktopState.Settings
                && Models.DesktopState.settingsSection === Models.DesktopState.Account))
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

    /// A page or a sheet that is made when someone first needs it.
    component Later: Loader {
        active: false

        function made(): QtObject {
            active = true;
            return item;
        }
    }
    component Page: Later {
        required property int view
        readonly property bool current: Models.DesktopState.activeView === view

        onCurrentChanged: if (current) active = true
        Component.onCompleted: if (current) active = true
    }

    function openLauncher(projectId: string): void {
        const stage = stagePage.item as SessionStage;
        if (!projectId && Models.DesktopState.activeView === Models.DesktopState.Sessions && !views.dosiCanvas && stage && stage.focusLauncher())
            return;
        (launcherSheet.made() as LauncherSheet).openFor(projectId);
    }
    function showDetails(sessionId: string): void {
        (detailsSheet.made() as SessionDetails).openSession(sessionId);
    }
    function showSharing(sessionId: string): void {
        (shareSheet.made() as ShareSheet).openSession(sessionId);
    }
    function showHistory(): void {
        (historySheet.made() as HistoryView).openModal();
    }
    function askToQuit(restarts: bool): void {
        (quitQuestion.made() as QuitDialog).request(restarts);
    }
    function openNewProject(): void {
        (projectsPage.made() as ProjectsView).openCreate();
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
        focusStage();
    }
    function focusStage(): void {
        (stagePage.item as SessionStage)?.scheduleTerminalFocus();
    }
    function comeToFront(): void {
        if (!window.active)
            Models.DesktopState.bringToFront();
    }
    /// Dosi takes Find while the keyboard is in its panel or no session is in front. Otherwise the chat of that session does.
    function findsInDosi(): bool {
        const desktop = Models.DesktopState;
        return desktop.dosiOpen && desktop.sidebarOpen && Models.Dosi.thread.count > 0
            && (desktop.dosiTakesKeys || Models.AppState.frontSessionId().length === 0);
    }
    function closeInFront(): void {
        const id = Models.DesktopState.selectedSessionId;
        if (views.dosiCanvas)
            Models.DesktopState.dosiCanvasShown = false;
        else
            closeConfirmation.ask(id, Models.Sessions.presentationForSession(id).name || "");
    }
    /// Whether a command of Models.Shortcuts can run now.
    function canPerform(command: string): bool {
        const desktop = Models.DesktopState;
        const front = Models.AppState.frontSessionId();
        const session = Models.Sessions.presentationForSession(front);
        const stage = desktop.activeView === Models.DesktopState.Sessions && !views.dosiCanvas;
        const selected = stage && desktop.selectedSessionId.length > 0;
        const staged = stage && desktop.stagedSessionIds.length > 0;
        const possible = {
            close: selected || views.dosiCanvas,
            minimize: selected,
            zoom: selected,
            details: selected,
            leftTerminal: selected,
            rightTerminal: selected,
            upTerminal: selected,
            downTerminal: selected,
            previousTerminal: staged,
            nextTerminal: staged,
            numberedTerminal: staged,
            layout: stage,
            share: front.length > 0,
            canvas: front.length > 0,
            canvasFiles: front.length > 0,
            canvasBrowser: session.canControl === true,
            face: session.canSwitchFace === true,
            findInChat: front.length > 0 || window.findsInDosi(),
            newProject: window.accountReady,
            dosi: desktop.dosiOn,
            stopDosi: Models.Dosi.busy && desktop.dosiOpen && desktop.sidebarOpen,
            notes: notes.offered
        };
        return possible[command] ?? true;
    }
    /// Runs a command of Models.Shortcuts. The digit is for "Session 1 to 9".
    function perform(command: string, number: int): void {
        const desktop = Models.DesktopState;
        const front = Models.AppState.frontSessionId();
        const session = Models.Sessions.presentationForSession(front);
        const commands = {
            newTerminal: () => window.openLauncher(""),
            sameAgent: () => Models.SessionActions.createSameAgent(),
            quickTerminal: () => Models.SessionActions.createQuick(),
            resume: () => window.showHistory(),
            close: () => window.closeInFront(),
            minimize: () => Models.SessionActions.minimize(desktop.selectedSessionId),
            zoom: () => desktop.toggleFocusForSelectedSession(),
            details: () => window.showDetails(desktop.selectedSessionId),
            share: () => session.isOwner === true ? window.showSharing(front) : window.showDetails(front),
            findInChat: () => window.findsInDosi() ? desktop.dosiFindRequested() : desktop.findRequested(front),
            face: () => Models.SessionActions.pickFace(front, session.shownFace === "chat" ? "terminal" : "chat"),
            canvas: () => Models.AppState.canvasOpen(front) ? Models.AppState.closeCanvas(front) : Models.AppState.openCanvas(front),
            canvasFiles: () => Models.AppState.openCanvas(front, "files"),
            canvasBrowser: () => Models.AppState.openCanvas(front, "browser"),
            previousTerminal: () => window.selectAdjacentSession(-1),
            nextTerminal: () => window.selectAdjacentSession(1),
            leftTerminal: () => window.openTerminalBeside("left"),
            rightTerminal: () => window.openTerminalBeside("right"),
            upTerminal: () => window.openTerminalBeside("up"),
            downTerminal: () => window.openTerminalBeside("down"),
            numberedTerminal: () => window.openNumberedTerminal(number),
            layout: () => desktop.setStageLayoutMode(desktop.stageLayoutMode === Models.DesktopState.Focus
                ? Models.DesktopState.Grid : Models.DesktopState.Focus),
            goTo: () => (commandPalette.made() as CommandPalette).open(),
            newProject: () => window.openNewProject(),
            sidebar: () => desktop.sidebarOpen = !desktop.sidebarOpen,
            dosi: () => Models.Dosi.state === "unavailable" ? desktop.showSettings(Models.DesktopState.Dosi) : desktop.toggleDosi(),
            stopDosi: () => Models.Dosi.stop(),
            notes: () => notes.open(),
            machines: () => (machinesSheet.made() as MachinesSheet).openAt(""),
            friends: () => desktop.togglePage(Models.DesktopState.People),
            settings: () => desktop.togglePage(Models.DesktopState.Settings),
            fullScreen: () => window.visibility = window.visibility === Window.FullScreen ? Window.Windowed : Window.FullScreen
        };
        commands[command]();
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
            (keepRunningQuestion.made() as KeepRunningQuestion).open();
        } else if (Models.DesktopSettings.keepRunning) {
            window.hide();
        } else {
            window.askToQuit(false);
        }
    }
    onNoticeChanged: if (noticeTimer.running) noticeTimer.restart()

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
            window.askToQuit(false);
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
            window.askToQuit(true);
        }

        target: Models.ApplicationLifecycle
    }
    Later {
        id: quitQuestion
        sourceComponent: QuitDialog {
            objectName: "window.quit"

            onAboutToShow: Models.DesktopState.bringToFront()
        }
    }
    Later {
        id: keepRunningQuestion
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

                onDetailsRequested: sessionId => window.showDetails(sessionId)
                onShareRequested: sessionId => window.showSharing(sessionId)
                onNewTerminalRequested: window.openLauncher("")
                onResumeRequested: window.showHistory()
                onPaletteRequested: (commandPalette.made() as CommandPalette).open()
                onNewProjectRequested: window.openNewProject()
                onAboutRequested: (aboutDialog.made() as AboutDialog).open()
                onNotesRequested: notes.open()
                onMachinesRequested: computer => (machinesSheet.made() as MachinesSheet).openAt(computer)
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

                    Page {
                        id: stagePage
                        view: Models.DesktopState.Sessions
                        sourceComponent: SessionStage {
                            interactionEnabled: !window.modalOpen && Models.DesktopState.activeView === Models.DesktopState.Sessions && !views.dosiCanvas
                            onInspectSessionRequested: id => window.showDetails(id)
                            onResumeRequested: window.showHistory()
                            onShareSessionRequested: id => window.showSharing(id)
                        }
                    }
                    Page {
                        id: projectsPage
                        view: Models.DesktopState.Projects
                        sourceComponent: ProjectsView {
                            onNewTerminalRequested: projectId => window.openLauncher(projectId)
                            onInspectSessionRequested: id => window.showDetails(id)
                            onShareSessionRequested: id => window.showSharing(id)
                        }
                    }
                    Page {
                        view: Models.DesktopState.People
                        sourceComponent: PeopleView {}
                    }
                    Page {
                        view: Models.DesktopState.Settings
                        sourceComponent: SettingsView {}
                    }
                    Loader {
                        active: views.dosiCanvas
                        sourceComponent: DosiCanvas {}
                    }
                }
                NoticePill {
                    id: appNotice

                    shown: window.updateNotice || window.notice.length > 0
                    identifier: "window.error"
                    text: window.updateNotice ? window.updateText : window.notice
                    actionText: window.updateNotice ? qsTr("Restart") : ""
                    onActionClicked: window.askToQuit(true)
                    onDismissed: {
                        if (window.updateNotice)
                            window.updateNoticeDismissed = true;
                        else
                            Models.AppState.clearError();
                    }

                    Timer {
                        id: noticeTimer
                        interval: 8000
                        running: !window.updateNotice && window.notice.length > 0
                        onTriggered: Models.AppState.clearError()
                    }
                    Connections {
                        target: Models.DesktopState
                        function onActiveViewChanged(): void { Models.AppState.clearError(); }
                        function onSelectedSessionIdChanged(): void { Models.AppState.clearError(); }
                    }
                }
                NoticePill {
                    shown: window.deviceNotice.length > 0 && !appNotice.shown
                    identifier: "window.devices"
                    sign: Models.Sessions.signNamed("hand")
                    text: window.deviceNotice
                    actionText: window.accountReady ? (Models.Devices.waitingReset.resetId !== undefined ? qsTr("Review…") : qsTr("Approve…"))
                        : Models.Devices.approvalCode.length > 0 ? qsTr("Show code") : qsTr("Open Settings")
                    onActionClicked: Models.DesktopState.showSettings(Models.DesktopState.Account, window.accountReady)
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
            window.focusStage();
        }

        target: Models.SessionActions
    }
    KeyboardRest {
        onRested: window.focusStage()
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
    Later {
        id: detailsSheet
        sourceComponent: SessionDetails {
            onShareRequested: sessionId => window.showSharing(sessionId)
        }
    }
    Later {
        id: shareSheet
        sourceComponent: ShareSheet {}
    }
    Later {
        id: historySheet
        sourceComponent: HistoryView {}
    }
    Later {
        id: machinesSheet
        sourceComponent: MachinesSheet {}
    }
    Later {
        id: launcherSheet
        sourceComponent: LauncherSheet {
            onResumeRequested: window.showHistory()
        }
    }
    Timer {
        interval: 1000
        running: true

        onTriggered: launcherSheet.active = true
    }
    Later {
        id: commandPalette
        sourceComponent: CommandPalette {
            offers: command => window.canPerform(command)
            onCommandRequested: command => window.perform(command, 0)
        }
    }
    Later {
        id: aboutDialog
        sourceComponent: AboutDialog {}
    }
    Later {
        id: signInSheet
        sourceComponent: SignInSheet {}
    }
    Connections {
        function onSignInRequested() {
            (signInSheet.made() as SignInSheet).open();
        }
        function onQuitRequested() {
            window.askToQuit(false);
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
    // Escape leaves Settings and Friends for the work that was in front.
    Shortcut {
        sequences: [StandardKey.Cancel]
        enabled: !window.modalOpen && (Models.DesktopState.activeView === Models.DesktopState.Settings
            || Models.DesktopState.activeView === Models.DesktopState.People)
        onActivated: Models.DesktopState.leavePage()
    }
    CloseSessionDialog {
        id: closeConfirmation
        objectName: "window.closeConfirmation"
    }
}
