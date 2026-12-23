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

    component Page: Later {
        required property int view
        readonly property bool current: Models.DesktopState.activeView === view

        onCurrentChanged: if (current) active = true
        Component.onCompleted: if (current) active = true
    }

    color: KodosiTheme.ground
    flags: KodosiTheme.drawsTitleBar
        ? Qt.Window | Qt.ExpandedClientAreaHint | Qt.NoTitleBarBackgroundHint | Qt.CustomizeWindowHint
        : Qt.Window
    height: 820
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
                        }
                    }
                    Page {
                        id: projectsPage
                        view: Models.DesktopState.Projects
                        sourceComponent: ProjectsView {}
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

        target: Models.SessionActions
    }
    KeyboardRest {
        onRested: sheets.stage?.takeKeys()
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
}
