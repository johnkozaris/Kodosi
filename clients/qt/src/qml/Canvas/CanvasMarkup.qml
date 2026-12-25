pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import QtQuick.Shapes
import Kodosi.Models 1.0 as Models

/// A picture of what the canvas showed. A person draws on it without touching the thing itself, and sends it with a note.
FocusScope {
    id: root

    /// The session that the picture is taken from. The drawing goes back to this run of it.
    required property var session
    /// The thing on its canvas.
    required property string key
    required property string title
    /// The page in the picture, if it shows the browser. Another one can be open by the time the drawing goes out.
    required property string address
    /// The page that gives the picture of itself. Without one, the picture comes from the session's computer.
    required property LocalWebView page
    /// What had the keyboard before.
    required property Item typedIn
    property url picture
    readonly property bool ready: shown.status === Image.Ready
    property Pen pen: red
    /// What the person drew, from the first stroke to the last. Each one is a list of its pieces.
    property var strokes: []
    readonly property bool empty: strokes.length === 0 && note.text.trim().length === 0
    property bool sending: false

    signal closed()
    signal arrived()

    function open(): void {
        forceActiveFocus();
        if (page)
            page.picture(source => root?.take(source));
        else
            Models.CanvasFiles.takePicture(session.id, key);
    }
    /// Without a source there is no picture. A note has said why, or the page is gone.
    function take(source: string): void {
        if (source.length > 0)
            picture = source;
        else
            closed();
    }
    function undo(): void {
        for (const piece of strokes[strokes.length - 1])
            piece.destroy();
        strokes = strokes.slice(0, -1);
    }
    function send(): void {
        if (empty || sending)
            return;
        // This view can be gone by the time the picture is there.
        const [id, incarnation, thing, shown, words] = [session.id, session.incarnationId, key, address, note.text];
        sending = marked.grabToImage(result => Models.Canvas.mark(id, incarnation, thing, shown, result.image, words));
    }

    Accessible.role: Accessible.Pane
    Accessible.name: qsTr("Markup")
    // Escape leaves a drawing alone. Only the key throws it away.
    Keys.onEscapePressed: if (empty && !sending) closed()
    onReadyChanged: if (activeFocus) note.forceActiveFocus()

    component Pen: KKey {
        id: choice

        required property color tint
        /// A part of the picture's diagonal, so a stroke looks alike on every picture.
        property real part: 0.0065

        implicitWidth: 24
        implicitHeight: 24
        radius: 12
        focusPolicy: Qt.TabFocus
        tip: Accessible.name
        Accessible.selected: root.pen === choice
        contentItem: Item {
            Rectangle {
                anchors.centerIn: parent
                width: 18
                height: 18
                radius: 9
                color: choice.tint
                border.width: 1
                border.color: KodosiTheme.alpha(KodosiTheme.inkFaint, 0.5)
            }
        }
        background: Rectangle {
            radius: 12
            color: "transparent"
            border.width: root.pen === choice ? 2 : 0
            border.color: KodosiTheme.ink
        }
        onClicked: root.pen = choice
    }
    component Piece: Shape {
        id: piece

        required property Pen pen
        required property string path

        anchors.fill: parent
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            strokeColor: piece.pen.tint
            strokeWidth: Math.max(2, Math.hypot(marked.width, marked.height) * piece.pen.part)
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin

            PathSvg { path: piece.path }
        }
    }
    component Line: Rectangle {
        Layout.fillWidth: true
        Layout.preferredHeight: 1
        color: KodosiTheme.alpha(KodosiTheme.hairline, 0.6)
    }

    Connections {
        function onPictured(sessionId: string, key: string, source: string): void {
            if (sessionId === root.session.id && key === root.key)
                root.take(source);
        }

        enabled: !root.ready
        target: Models.CanvasFiles
    }
    Connections {
        function onMarked(sessionId: string, arrived: bool): void {
            if (sessionId !== root.session.id)
                return;
            root.sending = false;
            if (arrived)
                root.arrived();
        }

        enabled: root.sending
        target: Models.Canvas
    }
    // Nothing below takes the pointer.
    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.AllButtons
        hoverEnabled: true
        onWheel: {}
    }
    Spinner {
        anchors.centerIn: parent
        size: 18
        visible: !root.ready
    }
    Rectangle {
        anchors.fill: parent
        visible: root.ready
        color: KodosiTheme.sheet

        ColumnLayout {
            anchors.fill: parent
            spacing: 0

            RowLayout {
                Layout.fillWidth: true
                Layout.margins: 6
                Layout.rightMargin: 10
                enabled: !root.sending
                spacing: root.width < 340 ? 2 : 8

                KButton {
                    text: qsTr("Cancel")
                    variant: KButton.Ghost
                    compact: true
                    onClicked: root.closed()
                }
                Footnote {
                    Layout.fillWidth: true
                    text: root.title
                    font.weight: Font.DemiBold
                    elide: Text.ElideMiddle
                }
                Pen { id: red; tint: KodosiTheme.penRed; Accessible.name: qsTr("Red") }
                Pen { tint: KodosiTheme.penBlue; Accessible.name: qsTr("Blue") }
                Pen { tint: KodosiTheme.penInk; Accessible.name: qsTr("Ink") }
                Pen { id: highlighter; tint: KodosiTheme.penHighlight; part: 0.028; Accessible.name: qsTr("Highlight") }
                KIconButton {
                    glyph: "undo"
                    size: 26
                    focusPolicy: Qt.TabFocus
                    enabled: root.strokes.length > 0
                    Accessible.name: qsTr("Undo")
                    onClicked: root.undo()
                }
                KIconButton {
                    glyph: "trash"
                    size: 26
                    focusPolicy: Qt.TabFocus
                    enabled: root.strokes.length > 0
                    Accessible.name: qsTr("Clear")
                    onClicked: {
                        while (root.strokes.length > 0)
                            root.undo();
                    }
                }
            }
            Line {}
            Rectangle {
                Layout.fillWidth: true
                Layout.fillHeight: true
                color: KodosiTheme.well

                // It has the size of the picture and only looks smaller, so the agent gets what the person sees, in full detail.
                Item {
                    id: marked

                    anchors.centerIn: parent
                    width: shown.implicitWidth
                    height: shown.implicitHeight
                    scale: root.ready ? Math.min((parent.width - 16) / width, (parent.height - 16) / height) : 1
                    clip: true
                    Accessible.role: Accessible.Graphic
                    Accessible.name: root.title

                    Image {
                        id: shown

                        source: root.picture
                        asynchronous: true
                        cache: false
                        mipmap: true
                        onStatusChanged: {
                            if (status !== Image.Error)
                                return;
                            Models.CanvasFiles.reportUnreadable();
                            root.closed();
                        }
                    }
                    // What shines through is blended as a whole, or it would be darker wherever a stroke meets itself.
                    Item {
                        id: highlights

                        anchors.fill: parent
                        opacity: 0.42
                        layer.enabled: true
                        layer.smooth: true
                        layer.textureSize: Qt.size(width, height)
                    }
                    Item {
                        id: lines

                        anchors.fill: parent
                    }
                    MouseArea {
                        property point last
                        property Piece piece: null
                        /// The piece up to the middle between the last two points. From there it still has to turn.
                        property string path: ""

                        /// A stroke grows in short pieces, so a move at the end of a long one costs no more than at its beginning.
                        function begin(x: real, y: real): void {
                            path = "M " + x + " " + y;
                            // A tap leaves a dot, which needs a line of some length.
                            piece = ink.createObject(root.pen === highlighter ? highlights : lines, { pen: root.pen, path: path + " l 0.5 0" }) as Piece;
                            root.strokes[root.strokes.length - 1].push(piece);
                        }

                        anchors.fill: parent
                        enabled: !root.sending
                        preventStealing: true
                        cursorShape: Qt.CrossCursor

                        onPressed: mouse => {
                            last = Qt.point(mouse.x, mouse.y);
                            root.strokes = root.strokes.concat([[]]);
                            begin(mouse.x, mouse.y);
                        }
                        onPositionChanged: mouse => {
                            const middle = Qt.point((last.x + mouse.x) / 2, (last.y + mouse.y) / 2);
                            path += " Q " + last.x + " " + last.y + " " + middle.x + " " + middle.y;
                            last = Qt.point(mouse.x, mouse.y);
                            if (path.length > 8000) {
                                piece.path = path;
                                begin(middle.x, middle.y);
                            }
                            piece.path = path + " L " + last.x + " " + last.y;
                        }
                    }
                }
            }
            Line {}
            RowLayout {
                Layout.fillWidth: true
                Layout.margins: 8
                Layout.leftMargin: 10
                Layout.rightMargin: 10
                spacing: 8

                KTextField {
                    id: note

                    Layout.fillWidth: true
                    readOnly: root.sending
                    placeholderText: qsTr("Add a note about your markup…")
                    Accessible.name: placeholderText
                    onAccepted: root.send()
                }
                KButton {
                    text: qsTr("Send to chat")
                    iconName: "send"
                    variant: KButton.Primary
                    compact: true
                    working: root.sending
                    enabled: !root.empty && !root.sending
                    onClicked: root.send()
                }
            }
        }
    }
    Component {
        id: ink

        Piece {}
    }
}
