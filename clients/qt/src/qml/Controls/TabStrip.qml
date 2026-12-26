import QtQuick

/// Tabs in a row. Where there is no room for all, the wheel moves them, and the one that someone is at stays in sight.
Flickable {
    id: root

    default property alias tabs: row.data
    property alias add: row.add

    /// The tab that someone is at.
    property Item at: null

    function keepInView(tab: Item): void {
        at = tab;
        Qt.callLater(show);
    }
    function show(): void {
        if (!at)
            return;
        row.forceLayout();
        positionViewAtChild(at, Flickable.Contain);
    }

    implicitWidth: row.implicitWidth
    implicitHeight: 26
    contentWidth: row.implicitWidth
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    onWidthChanged: Qt.callLater(show)

    WheelHandler {
        onWheel: event => {
            const step = event.pixelDelta.x || event.pixelDelta.y || (event.angleDelta.x || event.angleDelta.y) / 2;
            root.contentX = Math.max(0, Math.min(root.contentWidth - root.width, root.contentX - step));
        }
    }
    Row {
        id: row

        anchors.verticalCenter: parent.verticalCenter
        spacing: 2
        Accessible.role: Accessible.PageTabList
        Accessible.name: root.Accessible.name
    }
}
