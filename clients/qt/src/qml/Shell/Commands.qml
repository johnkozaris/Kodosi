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
    readonly property bool covered: Models.Windows.modalOpen || Models.DesktopFiles.busy

    /// Dosi takes Find while the keyboard is in its panel or no session is in front. Otherwise the chat of that session does.
    function findsInDosi(): bool {
        return Models.Workbench.dosiOpen && Models.Workbench.sidebarOpen && Models.Dosi.thread.count > 0
            && (Models.Workbench.dosiTakesKeys || Models.AppState.frontSessionId().length === 0);
    }
    function openBeside(direction: string): void {
        const id = Models.SessionTiling.neighbor(Models.Stage.selected, direction);
        if (id.length > 0)
            Models.SessionOpener.activate(id);
    }
    function openNumbered(number: int): void {
        const staged = Models.Stage.staged;
        Models.SessionOpener.activate(staged[number === 9 ? staged.length - 1 : Math.min(number, staged.length) - 1]);
    }
    /// Whether a command can run now.
    function can(command: string): bool {
        const front = Models.AppState.frontSessionId();
        const session = Models.Sessions.of(front).fields;
        const stage = Models.Workbench.page === Models.Workbench.Sessions && !root.dosiCanvas;
        const selected = stage && Models.Stage.selected.length > 0;
        const staged = stage && Models.Stage.staged.length > 0;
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
            stopDosi: Models.Dosi.busy && Models.Workbench.dosiOpen && Models.Workbench.sidebarOpen,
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
            close: () => root.dosiCanvas ? Models.Workbench.dosiCanvasShown = false : Ask.close([Models.Stage.selected]),
            minimize: () => Models.Stage.minimize(Models.Stage.selected),
            zoom: () => Models.Stage.toggleFocus(),
            details: () => Ask.details(Models.Stage.selected),
            share: () => session.isOwner === true ? Ask.share(front) : Ask.details(front),
            findInChat: () => root.findsInDosi() ? Ask.findInDosi() : Ask.find(front),
            face: () => Models.SessionActions.pickFace(front, session.shownFace === "chat" ? "terminal" : "chat"),
            canvas: () => Models.AppState.canvasOpen(front) ? Models.AppState.closeCanvas(front) : Models.AppState.openCanvas(front),
            canvasFiles: () => Models.AppState.openCanvas(front, "files"),
            canvasBrowser: () => Models.AppState.openCanvas(front, "browser"),
            previousTerminal: () => Models.SessionOpener.activateNext(-1),
            nextTerminal: () => Models.SessionOpener.activateNext(1),
            leftTerminal: () => root.openBeside("left"),
            rightTerminal: () => root.openBeside("right"),
            upTerminal: () => root.openBeside("up"),
            downTerminal: () => root.openBeside("down"),
            numberedTerminal: () => root.openNumbered(number),
            layout: () => Models.Stage.mode = Models.Stage.mode === Models.Stage.Focus ? Models.Stage.Grid : Models.Stage.Focus,
            goTo: () => Ask.palette(),
            newProject: () => Ask.newProject(),
            sidebar: () => Models.Workbench.sidebarOpen = !Models.Workbench.sidebarOpen,
            dosi: () => Models.Dosi.status.state === "unavailable" ? Models.Workbench.showSettings(Models.Workbench.Dosi) : Models.Workbench.toggleDosi(),
            stopDosi: () => Models.Dosi.stop(),
            notes: () => Ask.notes(),
            machines: () => Ask.machines(""),
            friends: () => Models.Workbench.togglePage(Models.Workbench.People),
            settings: () => Models.Workbench.togglePage(Models.Workbench.Settings),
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
                    Models.Windows.bringToFront();
                root.run(modelData.action, modelData.number);
            }
        }
    }
    // Escape leaves Settings and Friends for the work that was in front.
    Shortcut {
        sequences: [StandardKey.Cancel]
        enabled: !root.covered && (Models.Workbench.page === Models.Workbench.Settings
            || Models.Workbench.page === Models.Workbench.People)
        onActivated: Models.Workbench.leavePage()
    }
}
