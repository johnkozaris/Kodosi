import QtQuick
import Kodosi.Models 1.0 as Models

/// The marks on a thing of a canvas. Their page lies over the thing once there is something to see.
Item {
    id: root

    required property CanvasItem thing
    /// What they cover of it, and how far down that begins, below the thing's own bars.
    readonly property Item covered: (thing.view as CanvasBrowser)?.page ?? thing.view
    readonly property real offset: (thing.view as CanvasBrowser)?.page.y ?? (thing.view as CanvasDocument)?.barHeight ?? 0
    /// What the canvas knows of them.
    readonly property var drawn: (thing.canvas?.marks ?? []).find(marks => marks.key === thing.key) ?? null
    /// They are open here.
    property MarksPage page: null
    readonly property bool open: !!page
    /// Who had the keyboard before.
    property Item typedIn: null
    readonly property bool typing: thing.view?.typing === true
    /// With a change of any of these they can open by themselves.
    readonly property var sight: [thing.takesMarks, typing, open, drawn]

    /// The person opens them, or puts them away.
    function press(): void {
        if (page)
            page.dismiss();
        else
            show(true);
    }
    function show(asked: bool): void {
        typedIn = Window.activeFocusItem;
        const takesKeys = asked || covered.activeFocus;
        (thing.view as CanvasDocument)?.hold();
        page = DocumentViews.openMarks(root, asked, takesKeys);
    }
    /// The engine says when they open by themselves.
    function look(): void {
        if (thing.takesMarks && !open && Models.Canvas.look(thing.sessionId, typing))
            show(false);
    }
    /// They are done here. A page goes on at this line, or where it was, before they go.
    function putAway(line: real, drawn: bool): void {
        const page = root.page;
        const end = () => {
            if (root?.page !== page)
                return;
            const typed = page.activeFocus ? typedIn : null;
            page.place = null;
            root.page = null;
            typed?.forceActiveFocus();
        };
        // A thing that went out of sight can open them again. The person did not put them away.
        if (visible)
            Models.Canvas.putAwayMarks(thing.sessionId, thing.key, drawn);
        const scrolls = thing.view as CanvasPage;
        if (scrolls)
            scrolls.rest(line, end);
        else
            end();
    }
    /// Gives what the thing shows now. A page makes a picture of itself. The session's computer has the others.
    function see(done: var): void {
        const shows = thing.file ? { revision: thing.file.revision } : { address: Models.Canvas.address(thing.sessionId, thing.key) };
        const tell = (place, picture) => done(picture && { place: Object.assign({ shows: shows }, place), picture: picture });
        if (thing.page)
            thing.page.see(tell);
        else
            Models.CanvasFiles.takeStill(thing.sessionId, thing.key, (mime, data, width, height) =>
                tell({ width: width, height: height, whole: height }, mime && { mime: mime, data: data, top: 0, over: [] }));
    }

    // The engine hears of them in this turn too, after this.
    onSightChanged: Qt.callLater(look)
    onVisibleChanged: if (!visible) page?.dismiss()
    Component.onDestruction: if (page) page.place = null

    // Nothing reaches what they cover.
    Binding {
        target: root.covered
        property: "enabled"
        value: !root.open
    }
}
