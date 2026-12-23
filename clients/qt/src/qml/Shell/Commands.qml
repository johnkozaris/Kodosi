pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQml
import QtQuick
import Kodosi.Models 1.0 as Models

/// Runs the commands of Models.Shortcuts, for the keyboard and for the palette.
Item {
    id: root

    /// Dosi's canvas covers the page.
    required property bool dosiCanvas
    readonly property bool covered: Models.DesktopState.modalOpen || Models.DesktopFiles.busy
    readonly property var desktop: Models.DesktopState

    /// Dosi takes Find while the keyboard is in its panel or no session is in front. Otherwise the chat of that session does.
    function findsInDosi(): bool {
        return desktop.dosiOpen && desktop.sidebarOpen && Models.Dosi.thread.count > 0
            && (desktop.dosiTakesKeys || Models.AppState.frontSessionId().length === 0);
    }
    function openBeside(direction: string): void {
        const id = Models.SessionTiling.neighbor(desktop.selectedSessionId, direction);
        if (id.length > 0)
            Models.SessionActions.activate(id);
    }
    function openNumbered(number: int): void {
        const staged = desktop.stagedSessionIds;
        Models.SessionActions.activate(staged[number === 9 ? staged.length - 1 : Math.min(number, staged.length) - 1]);
    }
    /// Whether a command can run now.
    function can(command: string): bool {
        const front = Models.AppState.frontSessionId();
        const session = Models.Sessions.of(front).fields;
        const stage = desktop.activeView === Models.DesktopState.Sessions && !root.dosiCanvas;
        const selected = stage && desktop.selectedSessionId.length > 0;
        const staged = stage && desktop.stagedSessionIds.length > 0;
        const possible = {
            close: selected || root.dosiCanvas,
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
            findInChat: front.length > 0 || root.findsInDosi(),
            newProject: Models.Account.ready,
            dosi: Models.Dosi.on,
            stopDosi: Models.Dosi.busy && desktop.dosiOpen && desktop.sidebarOpen,
            notes: Models.Notes.offered
        };
        return possible[command] ?? true;
    }
    /// The digit is for "Session 1 to 9".
    function run(command: string, number: int): void {
        const front = Models.AppState.frontSessionId();
        const session = Models.Sessions.of(front).fields;
        const window = root.Window.window;
        const commands = {
            newTerminal: () => Ask.launcher(""),
            sameAgent: () => Models.SessionActions.createSameAgent(),
            quickTerminal: () => Models.SessionActions.createQuick(),
            resume: () => Ask.history(),
            close: () => root.dosiCanvas ? desktop.dosiCanvasShown = false : Ask.close([desktop.selectedSessionId]),
            minimize: () => desktop.minimize(desktop.selectedSessionId),
            zoom: () => desktop.toggleFocusForSelectedSession(),
            details: () => Ask.details(desktop.selectedSessionId),
            share: () => session.isOwner === true ? Ask.share(front) : Ask.details(front),
            findInChat: () => root.findsInDosi() ? Ask.findInDosi() : Ask.find(front),
            face: () => Models.SessionActions.pickFace(front, session.shownFace === "chat" ? "terminal" : "chat"),
            canvas: () => Models.AppState.canvasOpen(front) ? Models.AppState.closeCanvas(front) : Models.AppState.openCanvas(front),
            canvasFiles: () => Models.AppState.openCanvas(front, "files"),
            canvasBrowser: () => Models.AppState.openCanvas(front, "browser"),
            previousTerminal: () => Models.SessionActions.activateNext(-1),
            nextTerminal: () => Models.SessionActions.activateNext(1),
            leftTerminal: () => root.openBeside("left"),
            rightTerminal: () => root.openBeside("right"),
            upTerminal: () => root.openBeside("up"),
            downTerminal: () => root.openBeside("down"),
            numberedTerminal: () => root.openNumbered(number),
            layout: () => desktop.setStageLayoutMode(desktop.stageLayoutMode === Models.DesktopState.Focus
                ? Models.DesktopState.Grid : Models.DesktopState.Focus),
            goTo: () => Ask.palette(),
            newProject: () => Ask.newProject(),
            sidebar: () => desktop.sidebarOpen = !desktop.sidebarOpen,
            dosi: () => Models.Dosi.status.state === "unavailable" ? desktop.showSettings(Models.DesktopState.Dosi) : desktop.toggleDosi(),
            stopDosi: () => Models.Dosi.stop(),
            notes: () => Ask.notes(),
            machines: () => Ask.machines(""),
            friends: () => desktop.togglePage(Models.DesktopState.People),
            settings: () => desktop.togglePage(Models.DesktopState.Settings),
            fullScreen: () => window.visibility = window.visibility === Window.FullScreen ? Window.Windowed : Window.FullScreen
        };
        commands[command]();
    }

    Instantiator {
        model: Models.Shortcuts.bindings

        Shortcut {
            required property var modelData

            autoRepeat: modelData.repeats
            context: modelData.everywhere ? Qt.ApplicationShortcut : Qt.WindowShortcut
            enabled: !root.covered
            sequences: modelData.sequences

            onActivated: {
                if (!root.can(modelData.action))
                    return;
                if (modelData.everywhere && !root.Window.window.active)
                    root.desktop.bringToFront();
                root.run(modelData.action, modelData.number);
            }
        }
    }
    // Escape leaves Settings and Friends for the work that was in front.
    Shortcut {
        sequences: [StandardKey.Cancel]
        enabled: !root.covered && (Models.DesktopState.activeView === Models.DesktopState.Settings
            || Models.DesktopState.activeView === Models.DesktopState.People)
        onActivated: Models.DesktopState.leavePage()
    }
}
