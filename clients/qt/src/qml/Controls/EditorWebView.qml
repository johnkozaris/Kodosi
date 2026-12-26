import Kodosi 1.0
import QtQuick
import QtWebChannel
import QtWebEngine
import Kodosi.Models 1.0 as Models

LocalWebView {
    id: root

    required property string entryPoint
    required property string hostScript
    required property QtObject pageBridge
    property var scripts: []
    signal rendererLost()

    url: entryPoint
    profile: Models.CanvasWeb.viewProfile
    webChannel: WebChannel {
        registeredObjects: [root.pageBridge, root.teller, app]
    }
    userScripts.collection: [{
        name: "channel",
        sourceUrl: "qrc:///qtwebchannel/qwebchannel.js",
        injectionPoint: WebEngineScript.DocumentCreation,
        worldId: WebEngineScript.MainWorld
    }].concat(scripts)

    onNavigationRequested: request => {
        if (request.url.toString() === root.entryPoint)
            return;
        request.reject();
        if (request.navigationType === WebEngineNavigationRequest.LinkClickedNavigation && request.userInitiated)
            root.linkRequested(request.url);
    }
    onLoadingChanged: info => {
        if (info.status === WebEngineLoadingInfo.LoadSucceededStatus && info.url.toString() === root.entryPoint)
            runJavaScript(root.hostScript, WebEngineScript.MainWorld);
    }
    onRenderProcessTerminated: {
        root.rendererLost();
        root.reload();
    }

    // How every page looks and speaks. The app quits when each has said that it finished.
    QtObject {
        id: app

        readonly property string language: Models.DesktopSettings.currentLanguage
        readonly property real scale: KodosiTheme.textScale
        readonly property var look: KodosiTheme.viewLook

        signal finishing()

        function finished(): void {
            --Models.ApplicationLifecycle.writing;
        }

        WebChannel.id: "app"
    }
    Connections {
        function onFinishing(): void {
            ++Models.ApplicationLifecycle.writing;
            app.finishing();
        }

        target: Models.ApplicationLifecycle
    }
}
