pragma Singleton

import QtQuick

/// How a file on the canvas is named and drawn, by its kind.
QtObject {
    function isDocument(kind: string): bool {
        return kind === "document" || kind === "sheet" || kind === "presentation";
    }
    function glyph(kind: string): string {
        return kind === "document" ? "live-doc" : kind === "picture" || isDocument(kind) ? kind : "doc";
    }
    function name(kind: string, view: string): string {
        return view === "text" ? qsTr("Text") : kind === "picture" ? qsTr("Picture") : kind === "pdf" ? qsTr("PDF")
            : kind === "document" ? qsTr("Document") : kind === "sheet" ? qsTr("Sheet")
            : kind === "presentation" ? qsTr("Presentation") : qsTr("Page");
    }
    function size(bytes: real): string {
        return bytes >= 1048576 ? qsTr("%1 MB").arg((bytes / 1048576).toFixed(1))
            : bytes >= 1024 ? qsTr("%1 KB").arg(Math.round(bytes / 1024)) : qsTr("%1 bytes").arg(bytes);
    }
}
