import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// A thread with its search, the menu of its messages and the way back to its end.
Item {
    id: root

    required property Models.KeyedList thread
    /// The parts of a row that hold what someone looks for, and how one of them opens.
    required property var hitsOf
    required property var reveal
    required property bool draftable
    required property string draft
    property bool shown: visible
    property Look look: KodosiTheme.look
    property Look keyLook: null
    property real column: width - 16
    /// The found row is there. A part of it that opens now can still ask for the middle.
    property bool locating: false
    readonly property string foundPart: findBar.matchTarget
    property alias list: list

    signal draftWritten(string words)
    signal findEnded()

    function find(): void {
        findBar.find();
    }
    function toEnd(): void {
        list.toEnd();
    }
    function open(where: var): void {
        menu.discard();
        if (findBar.visible)
            findBar.close();
        list.open(where);
    }
    function showFound(): void {
        if (!findBar.visible || findBar.matchRow < 0)
            return;
        list.forceLayout();
        list.positionViewAtIndex(findBar.matchRow, ListView.Center);
        locating = true;
    }
    function centre(part: Item): void {
        if (!locating)
            return;
        locating = false;
        if (list.moving)
            return;
        list.forceLayout();
        const top = part.mapToItem(list.contentItem, 0, 0).y;
        const margin = Math.max(8, (list.height - part.height) / 2);
        list.contentY = Math.max(list.originY, Math.min(top - margin, list.lowest));
    }

    Accessible.role: Accessible.List
    onShownChanged: if (!shown) menu.discard()

    ChatFindBar {
        id: findBar

        anchors.top: parent.top
        anchors.horizontalCenter: parent.horizontalCenter
        width: root.column
        look: root.look
        thread: root.thread
        hitsOf: root.hitsOf
        onClosed: {
            // What the search showed last is what someone reads now.
            if (!list.following)
                list.note();
            root.findEnded();
        }
        onCurrentHitChanged: {
            root.locating = false;
            if (!currentHit)
                return;
            list.hold();
            root.reveal(root.thread.value(currentHit.row), currentHit.target);
            Qt.callLater(root.showFound);
        }
    }
    ChatMessageMenu {
        id: menu

        draftable: root.draftable
        draft: root.draft
        onWriteDraft: words => root.draftWritten(words)
        onFindRequested: root.find()
    }
    ChatList {
        id: list

        anchors.fill: parent
        anchors.topMargin: findBar.visible ? findBar.height + 4 : 0
        thread: root.thread
        paused: !root.shown || findBar.visible
        foundRow: findBar.matchRow
        onMenuRequested: (row, words, x, y) => menu.showFor(row, words, x, y)
    }
    LatestKey {
        shown: !list.following && !list.atYEnd
        terminalLook: root.keyLook
        onClicked: list.toEnd()
    }
}
