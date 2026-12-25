import QtQuick
import QtWebEngine

WebEngineView {
    id: root

    /// What the app itself puts above the page stays out of a picture of it.
    property bool pictured: false

    signal linkRequested(url target)

    /// Takes a picture of the page as it looks now, in every pixel of this screen. `done` gets its address, or an empty one.
    function picture(done: var): void {
        const size = Qt.size(Math.round(width * Screen.devicePixelRatio), Math.round(height * Screen.devicePixelRatio));
        pictured = grabToImage(result => {
            root.pictured = false;
            done(result.url.toString());
        }, size);
        if (!pictured)
            done("");
    }
    function cancelDialog(request: var): void {
        request.accepted = true;
        request.dialogReject();
    }

    settings.javascriptCanOpenWindows: false
    settings.javascriptCanAccessClipboard: false
    settings.localContentCanAccessFileUrls: false
    settings.localContentCanAccessRemoteUrls: false
    settings.errorPageEnabled: false
    settings.focusOnNavigationEnabled: false
    settings.navigateOnDropEnabled: false
    settings.screenCaptureEnabled: false
    settings.webRTCPublicInterfacesOnly: true

    onNewWindowRequested: request => {
        if (request.userInitiated)
            root.linkRequested(request.requestedUrl);
    }
    onContextMenuRequested: request => request.accepted = true
    onJavaScriptConsoleMessage: () => {}
    onPermissionRequested: permission => permission.deny()
    onFileDialogRequested: request => root.cancelDialog(request)
    onJavaScriptDialogRequested: request => root.cancelDialog(request)
    onColorDialogRequested: request => root.cancelDialog(request)
}
