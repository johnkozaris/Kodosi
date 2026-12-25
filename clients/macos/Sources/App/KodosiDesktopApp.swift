import AppKit
import KodosiBridge
import KodosiDesign
import KodosiLinks
import SwiftUI

public enum DesktopApp {
    public static var makeUpdateDriver: @MainActor () -> any AppUpdateDriver = { NoopUpdateDriver() }

    public static func main() {
        KodosiDesktopApp.main()
    }
}

struct KodosiDesktopApp: App {
    @NSApplicationDelegateAdaptor private var appDelegate: AppDelegate

    var body: some Scene {
        Window("Kodosi", id: AppWindow.main.rawValue) {
            RootView()
                .frame(minWidth: AppDelegate.minimumWindowSize.width, minHeight: AppDelegate.minimumWindowSize.height)
                .environment(appDelegate.dependencies)
                .appCore(appDelegate.dependencies)
                .environment(appDelegate.dependencies.workbench.keyboard)
                .environment(appDelegate.dependencies.notes)
                .environment(\.openURL, OpenURLAction { url in
                    ExternalOpen.openIfIsolated(url) ? .handled : .systemAction
                })
                .kodosiTheme()
                .defaultAppStorage(appDelegate.storageBootstrap.defaults)
        }
        .windowStyle(.hiddenTitleBar)
        .windowResizability(.contentMinSize)
        .defaultSize(width: 1280, height: 820)
        .defaultLaunchBehavior(.presented)
        .commands { KodosiCommands(dependencies: appDelegate.dependencies) }
        Window("Notes", id: AppWindow.notes.rawValue) {
            NotesWindowView()
                .environment(\.appWindow, .notes)
                .environment(appDelegate.dependencies)
                .appCore(appDelegate.dependencies)
                .environment(appDelegate.dependencies.workbench.keyboard)
                .environment(\.openURL, OpenURLAction { url in
                    ExternalOpen.openIfIsolated(url) ? .handled : .systemAction
                })
                .kodosiTheme(ground: false)
                .defaultAppStorage(appDelegate.storageBootstrap.defaults)
        }
        .windowStyle(.hiddenTitleBar)
        .windowResizability(.contentMinSize)
        .defaultSize(width: 880, height: 680)
        .defaultLaunchBehavior(.suppressed)
        .commandsRemoved()
        MenuBarExtra(isInserted: .constant(appDelegate.dependencies.settings.keepRunning
                || appDelegate.dependencies.listener.busy || appDelegate.dependencies.sessions.usingApp != nil))
        {
            MenuBarMenu(dependencies: appDelegate.dependencies)
        } label: {
            if appDelegate.dependencies.listener.busy {
                Image(icon: .listen).accessibilityLabel(Text("Record meeting"))
            } else {
                MenuBarMarkView()
            }
        }
    }
}

private struct MenuBarMarkView: View {
    var body: some View {
        Image("MenuBarMarkTemplate")
            .renderingMode(.template)
            .accessibilityLabel(Text("Kodosi"))
    }
}

private struct MenuBarMenu: View {
    let dependencies: AppDependencies

    var body: some View {
        Button("Open Kodosi") { dependencies.windows.showMain() }
        if dependencies.listener.busy {
            Button("Stop listening") { dependencies.listener.stop() }
                .disabled(dependencies.listener.phase == .stopping)
        }
        if let session = dependencies.sessions.usingApp {
            let control = dependencies.canvas.desktop(session)
            Divider()
            Text(verbatim: session.name)
            if let computer = control.state?.computer {
                Text(verbatim: computer.name)
            }
            if control.state?.canResume == true, control.state?.phase != .live {
                Button("Resume") { control.resume() }.disabled(control.changing)
            }
            Button("Stop control") { control.stop() }
        }
        if dependencies.notes.notebook != nil {
            Button("Notes") { dependencies.openNotes() }
        }
        Divider()
        Button("Quit Kodosi") { NSApp.terminate(nil) }
    }
}
