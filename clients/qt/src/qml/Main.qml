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

    readonly property bool modalOpen: Models.Windows.modalOpen || Models.DesktopFiles.busy
    /// The right side of a maximized window that is off the screen. Only Windows has one.
    property real hiddenWidth: 0

    color: KodosiTheme.ground
    flags: KodosiTheme.drawsTitleBar
        ? Qt.Window | Qt.ExpandedClientAreaHint | Qt.NoTitleBarBackgroundHint | Qt.CustomizeWindowHint
        : Qt.Window
    height: 820
    rightPadding: hiddenWidth
    title: qsTr("Kodosi")
    topPadding: 0
    visible: true
    width: 1280

    onClosing: close => {
        close.accepted = false;
        if (sheets.askToKeepRunning())
            return;
        if (Models.DesktopSettings.keepRunning)
            window.hide();
        else
            Ask.quit(false);
    }

    Binding {
        target: KodosiTheme
        property: "shown"
        value: window.visible && window.visibility !== Window.Minimized
    }

    Item {
        visible: KodosiTheme.drawsTitleBar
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
            }
            Item {
                Layout.fillHeight: true
                Layout.fillWidth: true
                Layout.topMargin: KodosiTheme.drawsTitleBar ? KodosiTheme.titleBarHeight : KodosiTheme.frameInset
                Layout.bottomMargin: KodosiTheme.frameInset
                Layout.rightMargin: KodosiTheme.frameInset

                Raised {
                    anchors.fill: parent
                    radius: KodosiTheme.radiusXl
                    fill: KodosiTheme.surface
                    solid: true
                }
                Item {
                    id: views

                    readonly property bool dosiCanvas: Models.Workbench.dosiCanvasShown && Models.Workbench.dosiOpen
                        && Models.Workbench.sidebarOpen && !!Models.Dosi.canvas.id
                    readonly property int page: dosiCanvas ? -1 : Models.Workbench.page

                    anchors.fill: parent
                    anchors.margins: 1

                    Shown {
                        id: stagePage
                        anchors.fill: parent
                        shown: views.page === Models.Workbench.Sessions
                        sourceComponent: SessionStage {
                            interactionEnabled: !window.modalOpen && stagePage.shown
                        }
                    }
                    Shown {
                        id: projectsPage
                        anchors.fill: parent
                        shown: views.page === Models.Workbench.Projects
                        sourceComponent: ProjectsView {}
                    }
                    Shown {
                        anchors.fill: parent
                        shown: views.page === Models.Workbench.People
                        sourceComponent: PeopleView {}
                    }
                    Shown {
                        anchors.fill: parent
                        shown: views.page === Models.Workbench.Settings
                        sourceComponent: SettingsView {}
                    }
                    Loader {
                        anchors.fill: parent
                        active: views.dosiCanvas
                        sourceComponent: DosiCanvas {}
                    }
                }
                Notices {
                    anchors.fill: parent
                }
            }
        }
    }
    WindowControls {
        visible: KodosiTheme.drawsTitleBar
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.topMargin: (KodosiTheme.titleBarHeight - height) / 2
        anchors.rightMargin: KodosiTheme.frameInset
    }
    TipLook {}
    Commands {
        id: shortcuts
        dosiCanvas: views.dosiCanvas
    }
    Sheets {
        id: sheets
        commands: shortcuts
        stage: stagePage.item as SessionStage
        onKept: window.hide()
    }
    NotesWindow {
        id: notes
    }
    Connections {
        function onNotes(): void {
            notes.open();
        }
        function onNewProject(): void {
            (projectsPage.made() as ProjectsView).openCreate();
        }

        target: Ask
    }
    Connections {
        function onNotesRequested(): void {
            Ask.notes();
        }
        function onQuitRequested(): void {
            Ask.quit(false);
        }

        target: Models.Tray
    }
    Connections {
        function onActivated(): void {
            sheets.stage?.takeKeys();
        }

        target: Models.SessionOpener
    }
    KeyboardRest {
        onRested: sheets.stage?.returnKeys()
    }
    Item {
        id: documentParking

        visible: false
        Component.onCompleted: DocumentViews.parking = documentParking
    }
    Connections {
        target: Models.Pipes
        function onResetAll() {
            DocumentViews.closeAll()
        }
    }
}
