pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import Kodosi.Models 1.0 as Models

Item {
    id: root

    signal tapped
    signal linkActivated(string link)
    signal fileRequested(string key)
    signal draftRequested(string text)
    signal finishedFinding
    signal pictureOpened(string name)

    required property Models.SessionChat chat
    required property bool shown
    required property var session
    required property Look look
    required property string agent
    required property string program
    required property var canvasFiles
    readonly property real column: Math.min(760, width - 28)
    readonly property real side: (width - column) / 2
    property bool following: true
    property bool settled: false

    function rowHits(line: var, needle: string): var {
        const has = text => !!text && String(text).toLowerCase().includes(needle)
        if (line.kind === "work") {
            const hits = []
            for (const thought of line.reasoning || []) {
                if (has(thought)) {
                    hits.push(line.id + ".thought")
                    break
                }
            }
            for (const entry of line.railEntries || []) {
                if (entry.kind === "fileBatch") {
                    for (const f of entry.files || []) {
                        if (has(f.path) || (f.lines || []).some(d => has(d.text))) {
                            hits.push(entry.id + ":" + (f.id || f.path || ""))
                            break
                        }
                    }
                } else if (entry.kind === "step") {
                    const detail = entry.detail || {}
                    const words = [entry.words, entry.name, entry.target, detail.command, detail.text,
                        detail.server, detail.tool, detail.input, detail.output, detail.error]
                    for (const child of detail.children || [])
                        words.push(child.name, child.model, child.text)
                    for (const f of detail.files || []) {
                        words.push(f.path)
                        for (const diff of f.lines || [])
                            words.push(diff.text)
                    }
                    for (const pair of detail.pairs || [])
                        words.push(pair.question, pair.answer)
                    if (words.some(has))
                        hits.push(entry.id)
                }
            }
            return hits
        }
        const words = [line.text, line.name, line.error, line.byName, line.summary, ...(line.files || [])]
        if (line.relay)
            words.push(line.relay.person, line.relay.agentLabel, line.relay.session, line.relay.project)
        for (const source of line.sources || [])
            words.push(source.label, source.url)
        return words.some(has) ? [line.id || ""] : []
    }
    function revealHit(rowIndex: int, target: string): void {
        const line = root.chat.thread.value(rowIndex)
        if (!line)
            return
        if (line.kind === "work") {
            root.chat.thread.open(line.id)
            if (target === line.id + ".thought") {
                root.chat.thread.open(target)
            } else if (target) {
                root.chat.thread.open(line.id + ".rail")
                const batch = line.railEntries?.find(entry => entry.kind === "fileBatch" && target.startsWith(entry.id + ":"))
                root.chat.thread.open(batch?.id ?? target)
            }
        } else if (line.kind === "reasoning" || line.kind === "sources") {
            root.chat.thread.open(line.id)
        }
    }
    function find(): void {
        findBar.find()
    }

    function toEnd(animated: bool): void {
        following = true
        chat.reading = {}
        const end = Math.max(list.originY, list.originY + list.contentHeight - list.height)
        if (animated && !KodosiTheme.reduceMotion) {
            latest.from = list.contentY
            latest.to = end
            latest.restart()
        } else {
            list.positionViewAtEnd()
        }
    }
    function hold(): void {
        following = false
    }
    function measure(): void {
        if (shown && following && !list.atYEnd && !latest.running && !findBar.visible)
            list.positionViewAtEnd()
    }
    function remember(): void {
        if (!chat || !chat.loaded || !list.count)
            return
        if (following) {
            chat.reading = {}
            return
        }
        const position = list.readingPosition()
        if (position)
            chat.reading = position
    }
    function finishScroll(): void {
        if (shown) {
            following = list.atYEnd
            remember()
        }
    }
    function restoreReading(): void {
        if (!following && chat && chat.reading.id)
            restore()
    }
    function restore(): void {
        if (!shown || !chat || !chat.loaded || !list.count || list.moving || findBar.visible)
            return
        list.forceLayout()
        const position = chat.reading
        following = !position.id || !list.restorePosition(position.id, position.offset, index =>
            root.shown && !root.following && !findBar.visible && root.chat.thread.value(index)?.id === position.id)
        if (following) {
            chat.reading = {}
            measure()
        }
    }

    objectName: "chat.thread"
    Accessible.role: Accessible.List
    Accessible.name: agent
    onChatChanged: {
        actions.discard()
        Qt.callLater(root.restore)
    }
    onShownChanged: {
        if (shown)
            Qt.callLater(root.restore)
        else {
            actions.discard()
            remember()
        }
    }

    ChatFindBar {
        id: findBar
        property bool locatingStep: false

        anchors.top: parent.top
        anchors.horizontalCenter: parent.horizontalCenter
        width: root.column
        look: root.look
        thread: root.chat.thread
        hitsOf: root.rowHits
        onClosed: {
            root.remember()
            root.finishedFinding()
        }
        onCurrentHitChanged: {
            locatingStep = false
            if (currentHit) {
                root.hold()
                root.revealHit(currentHit.row, currentHit.target)
                Qt.callLater(findBar.positionMatch)
            }
        }
        function positionMatch(): void {
            if (matchRow < 0 || !visible)
                return
            list.forceLayout()
            list.positionViewAtIndex(matchRow, ListView.Center)
            locatingStep = root.chat.thread.value(matchRow)?.kind === "work"
        }
    }
    ChatMessageMenu {
        id: actions
        draftable: root.shown && root.chat.canWrite && !root.chat.asking
        draft: root.chat.draft
        onWriteDraft: words => root.draftRequested(words)
        onFindRequested: root.find()
    }

    Connections {
        function onConversationChanged() {
            actions.discard()
            latest.stop()
            root.following = true
            root.settled = false
            if (findBar.visible)
                findBar.close()
            Qt.callLater(() => {
                root.measure()
                root.settled = true
            })
        }
        function onRenewed() {
            Qt.callLater(root.restore)
        }
        function onThreadChanged() {
            Qt.callLater(root.measure)
            if (root.chat.loaded && !root.settled)
                Qt.callLater(() => root.settled = true)
        }

        target: root.chat
    }

    component TurnFoot: Row {
        id: foot

        required property var line
        property bool keys: false
        property bool showKeys: false

        leftPadding: keys ? -6 : 0
        spacing: 8

        CopyKey {
            anchors.verticalCenter: parent.verticalCenter
            visible: foot.keys
            shown: foot.showKeys
            message: foot.line.text || ""
            terminalLook: root.look
            objectName: "chat.message.copy." + foot.line.id
        }
        Raised {
            anchors.verticalCenter: parent.verticalCenter
            visible: (foot.line.end || "done") !== "done"
            width: endTag.implicitWidth + 18
            height: KodosiTheme.scaled(20)
            radius: height / 2
            look: root.look
            fill: root.look.raised

            PlainLabel {
                id: endTag

                anchors.centerIn: parent
                text: foot.line.end === "stopped" ? qsTr("Stopped") : foot.line.end === "failed" ? qsTr("Failed")
                    : foot.line.end === "refused" ? qsTr("Refused") : ""
                color: root.look.inkMuted
                font.pixelSize: KodosiTheme.fontCaption
                font.weight: Font.Medium
            }
        }
        PlainLabel {
            anchors.verticalCenter: parent.verticalCenter
            visible: text.length > 0
            text: foot.line.worked || ""
            color: root.look.inkFaint
            font.pixelSize: KodosiTheme.fontCaption
        }
    }

    ChatList {
        id: list

        anchors.fill: parent
        anchors.topMargin: findBar.visible ? findBar.height + 4 : 0
        clip: true
        cacheBuffer: root.shown ? height : 0
        boundsBehavior: Flickable.StopAtBounds
        thread: root.chat.thread
        ScrollBar.vertical: KScrollBar {
            id: bar
            onPressedChanged: if (!pressed) root.finishScroll()
        }

        TapHandler {
            onTapped: root.tapped()
        }

        onWidthChanged: Qt.callLater(root.restoreReading)
        onContentHeightChanged: Qt.callLater(root.measure)
        onHeightChanged: Qt.callLater(root.measure)
        onCountChanged: Qt.callLater(root.measure)
        onContentYChanged: if (movingVertically || bar.pressed) root.following = atYEnd
        onMovementEnded: root.finishScroll()

        NumberAnimation {
            id: latest

            target: list
            property: "contentY"
            duration: KodosiTheme.motionSoft
            easing.type: Easing.OutCubic
            onFinished: Qt.callLater(root.measure)
        }

        header: Item {
            width: 1
            height: 6
        }
        footer: Item {
            width: 1
            height: 16
        }

        delegate: Item {
            id: entry

            required property var modelData
            required property int index
            readonly property var line: modelData
            readonly property string kind: line.kind || ""
            readonly property bool mine: kind === "person" && !line.relay
                && (!line.byId || !Models.Account.signedIn || line.byId === Models.Account.userId)
            readonly property bool agents: line.agents === true
            readonly property bool lead: agents && line.lead === true
            readonly property bool message: (kind === "answer" || kind === "plan" || kind === "person")
                && !line.live && !!line.text

            width: ListView.view.width
            height: body.y + body.height
            transformOrigin: Item.Bottom
            z: hover.hovered ? 2 : 1
            activeFocusOnTab: message
            Keys.onPressed: event => {
                if (entry.message && (event.key === Qt.Key_Menu || (event.key === Qt.Key_F10 && (event.modifiers & Qt.ShiftModifier)))) {
                    actions.showFor(entry, entry.line.text, root.side + 12, Math.min(entry.height, 32))
                    event.accepted = true
                }
            }
            ListView.onAdd: {
                if (root.shown && root.settled)
                    arrive.restart()
            }

            ParallelAnimation {
                id: arrive

                NumberAnimation { target: entry; property: "opacity"; from: 0; to: 1; duration: KodosiTheme.motionFade }
                NumberAnimation { target: entry; property: "scale"; from: 0.97; to: 1; duration: KodosiTheme.motionSpring; easing.type: Easing.OutCubic }
            }
            Rectangle {
                x: Math.max(0, root.side - 7)
                y: body.y
                height: body.height
                width: 2
                color: root.look.accentStrong
                visible: entry.index === findBar.matchRow || entry.activeFocus
            }
            TapHandler {
                enabled: entry.message
                acceptedButtons: Qt.RightButton
                onTapped: point => actions.showFor(entry, entry.line.text, point.position.x, point.position.y)
            }
            Loader {
                id: body

                x: root.side
                y: entry.kind === "day" ? 14 : entry.kind === "person" ? (entry.mine ? 18 : 16) : entry.agents ? (entry.lead ? 16 : 0) : 10
                width: root.column
                sourceComponent: entry.kind === "day" ? dayView
                    : entry.kind === "person" ? (entry.mine ? mineView : peerView)
                    : entry.agents ? agentView : entry.line.note === "reverted" ? revertedView : compactedView

                HoverHandler { id: hover }
            }

            Component {
                id: dayView

                DayDivider {
                    date: new Date(entry.line.at)
                    look: root.look
                    height: implicitHeight + 4
                }
            }
            Component {
                id: mineView

                PersonBubble {
                    id: mine

                    text: entry.line.text || ""
                    parts: Mentions.said(mine.text, entry.line.mentions || [])
                    handoff: entry.line.handoff || null
                    pictures: entry.line.pictures || []
                    files: entry.line.files || []
                    chat: root.chat
                    look: root.look
                    onLinkActivated: link => root.linkActivated(link)
                    onPictureOpened: name => root.pictureOpened(name)

                    CopyKey {
                        x: mine.bubbleStart - width - 6
                        y: mine.height - height - 5
                        size: 22
                        enabled: !entry.line.handoff && mine.text.length > 0
                        message: entry.line.text || ""
                        shown: hover.hovered
                        terminalLook: root.look
                        objectName: "chat.message.copy." + entry.line.id
                    }
                }
            }
            Component {
                id: peerView

                ChatPeerMessage {
                    line: entry.line
                    chat: root.chat
                    look: root.look
                    pointed: hover.hovered
                    onLinkActivated: link => root.linkActivated(link)
                    onPictureOpened: name => root.pictureOpened(name)
                }
            }
            Component {
                id: revertedView

                PlainLabel {
                    text: qsTr("Chat rewound. File changes remain.")
                    wrapMode: Text.Wrap
                    horizontalAlignment: Text.AlignHCenter
                    color: root.look.inkMuted
                    font.pixelSize: KodosiTheme.fontCaption
                }
            }
            Component {
                id: compactedView

                Item {
                    implicitHeight: KodosiTheme.scaled(22)

                    Raised {
                        anchors.centerIn: parent
                        width: compacted.implicitWidth + 20
                        height: KodosiTheme.scaled(22)
                        radius: height / 2
                        look: root.look
                        fill: root.look.raised

                        PlainLabel {
                            id: compacted

                            anchors.centerIn: parent
                            text: qsTr("compacted")
                            color: root.look.inkFaint
                            font.pixelSize: KodosiTheme.fontCaption
                            font.weight: Font.Medium
                        }
                    }
                }
            }
            Component {
                id: agentView

                Item {
                    implicitHeight: part.implicitHeight

                    Column {
                        id: part

                        width: parent.width

                        Row {
                            visible: entry.lead
                            topPadding: 2
                            bottomPadding: 2
                            spacing: 6
                            Accessible.role: Accessible.Heading
                            Accessible.name: root.agent

                            AgentMark {
                                anchors.verticalCenter: parent.verticalCenter
                                size: 17
                                program: root.program
                                account: root.session.programAccount ?? -1
                            }
                            PlainLabel {
                                id: name
                                anchors.verticalCenter: parent.verticalCenter
                                text: root.agent
                                color: root.look.ink
                                font.weight: Font.DemiBold
                            }
                            PlainLabel {
                                anchors.verticalCenter: parent.verticalCenter
                                text: (entry.kind === "now" ? new Date() : new Date(entry.line.at))
                                    .toLocaleTimeString(Qt.locale(), Locale.ShortFormat)
                                visible: entry.kind === "now" || entry.line.at > 0
                                color: root.look.inkFaint
                                font.pixelSize: KodosiTheme.fontCaption2
                            }
                        }
                        Loader {
                            width: part.width
                            sourceComponent: entry.kind === "answer" ? answerView
                                : entry.kind === "plan" ? planView
                                : entry.kind === "work" ? workView
                                : entry.kind === "reasoning" || entry.kind === "canvasFile" || entry.kind === "sources" ? traceView
                                : entry.kind === "pictures" ? picturesView
                                : entry.kind === "end" ? endView
                                : entry.kind === "now" ? nowView : noteView
                        }
                    }
                }
            }
            Component {
                id: answerView

                Column {
                    topPadding: 6
                    spacing: 2

                    AgentProse {
                        width: parent.width
                        rows: root.chat.prose(entry.line.id)
                        live: entry.line.live === true
                        look: root.look
                        onLinkActivated: link => root.linkActivated(link)
                    }
                    TurnFoot {
                        visible: entry.line.ends === true
                        line: entry.line
                        keys: true
                        showKeys: entry.line.latest === true || hover.hovered || entry.activeFocus
                    }
                }
            }
            Component {
                id: planView

                Column {
                    topPadding: 8
                    spacing: 6

                    Row {
                        spacing: 5

                        KIcon {
                            anchors.verticalCenter: parent.verticalCenter
                            size: KodosiTheme.scaled(11)
                            name: "tasks"
                            color: root.look.inkMuted
                        }
                        PlainLabel {
                            text: qsTr("Plan")
                            color: root.look.inkMuted
                            font.pixelSize: KodosiTheme.fontCaption
                            font.weight: Font.Medium
                        }
                    }
                    Item {
                        width: parent.width
                        implicitHeight: planProse.implicitHeight + 24

                        Raised {
                            anchors.fill: parent
                            radius: KodosiTheme.radiusLg
                            look: root.look
                            fill: root.look.raised
                        }
                        AgentProse {
                            id: planProse

                            x: 12
                            y: 12
                            width: parent.width - 24
                            rows: root.chat.prose(entry.line.id)
                            live: entry.line.live === true
                            look: root.look
                            onLinkActivated: link => root.linkActivated(link)
                        }
                    }
                    TurnFoot {
                        visible: entry.line.ends === true
                        line: entry.line
                        keys: true
                        showKeys: entry.line.latest === true || hover.hovered || entry.activeFocus
                    }
                }
            }
            Component {
                id: workView

                ChatWork {
                    topPadding: 4
                    line: entry.line
                    chat: root.chat
                    look: root.look
                    findTarget: entry.index === findBar.matchRow ? findBar.matchTarget : ""
                    locating: findBar.locatingStep && findTarget.length > 0
                    onStepLocated: step => {
                        if (!locating)
                            return
                        findBar.locatingStep = false
                        if (list.moving)
                            return
                        list.forceLayout()
                        const top = step.mapToItem(list.contentItem, 0, 0).y
                        const bottom = list.originY + list.contentHeight - list.height
                        const margin = Math.max(8, (list.height - step.height) / 2)
                        list.contentY = Math.max(list.originY, Math.min(top - margin, bottom))
                    }
                    onHeld: root.hold()
                    onLinkActivated: link => root.linkActivated(link)
                    onPictureOpened: name => root.pictureOpened(name)
                }
            }
            Component {
                id: traceView

                ChatTrace {
                    shown: root.shown
                    open: root.chat.thread.opened.includes(entry.line.id)
                    line: entry.line
                    look: root.look
                    available: entry.kind === "canvasFile" && root.canvasFiles.includes(entry.line.key)
                    onHeld: root.hold()
                    onToggleRequested: {
                        root.hold()
                        root.chat.thread.toggle(entry.line.id)
                    }
                    onFileRequested: key => root.fileRequested(key)
                    onLinkActivated: link => root.linkActivated(link)
                }
            }
            Component {
                id: picturesView

                Column {
                    id: shown

                    topPadding: 6
                    spacing: 6

                    ChatPictures {
                        chat: root.chat
                        pictures: entry.line.pictures || []
                        kind: "shown"
                        room: shown.width
                        look: root.look
                        onOpened: name => root.pictureOpened(name)
                    }
                    KReadOnlyText {
                        width: shown.width
                        visible: text.length > 0
                        text: entry.line.text || ""
                        color: root.look.inkMuted
                        font.pixelSize: KodosiTheme.fontFootnote
                        selectionColor: root.look.accent
                        selectedTextColor: root.look.accentInk
                        Accessible.ignored: true
                    }
                }
            }
            Component {
                id: endView

                TurnFoot {
                    topPadding: (entry.line.text || "").length > 0 ? 4 : 8
                    line: entry.line
                    keys: (entry.line.text || "").length > 0
                    showKeys: entry.line.latest === true || hover.hovered || entry.activeFocus
                }
            }
            Component {
                id: noteView

                Row {
                    id: notice

                    readonly property bool recap: entry.line.note === "recap"

                    topPadding: 10
                    spacing: 8

                    KIcon {
                        size: KodosiTheme.scaled(13)
                        y: 12
                        name: notice.recap ? "text-append" : entry.line.note === "signedOut" ? "key" : "warning"
                        solid: !notice.recap
                        color: notice.recap ? root.look.inkFaint : entry.line.note === "signedOut" ? root.look.accent : root.look.caution
                    }
                    Column {
                        width: parent.width - 21
                        spacing: notice.recap ? 3 : 4

                        KReadOnlyText {
                            width: parent.width
                            text: notice.recap ? qsTr("Recap")
                                : entry.line.note === "signedOut" ? qsTr("Needs you to sign in") : entry.line.error || ""
                            color: notice.recap ? root.look.inkMuted : root.look.ink
                            font.pixelSize: KodosiTheme.fontFootnote
                            font.weight: Font.DemiBold
                            selectionColor: root.look.accent
                        }
                        KReadOnlyText {
                            width: parent.width
                            visible: text.length > 0
                            text: entry.line.note === "signedOut" ? qsTr("Sign in with its own steps in the terminal.") : entry.line.text || ""
                            color: root.look.inkMuted
                            font.pixelSize: KodosiTheme.fontFootnote
                            selectionColor: root.look.accent
                        }
                    }
                }
            }
            Component {
                id: nowView

                Item {
                    implicitHeight: KodosiTheme.scaled(20) + (entry.lead ? 2 : 8)

                    WorkingLabel {
                        animate: root.shown
                        y: entry.lead ? 2 : 8
                        width: Math.min(implicitWidth, parent.width)
                        height: KodosiTheme.scaled(20)
                        text: entry.line.words || ""
                        color: root.look.accentStrong
                        objectName: "chat.live"
                    }
                }
            }
        }
    }
    AgentMark {
        anchors.centerIn: parent
        size: 40
        program: root.program
        account: root.session.programAccount ?? -1
        working: false
        opacity: root.chat.empty ? 1 : 0
        visible: opacity > 0

        Behavior on opacity { NumberAnimation { duration: KodosiTheme.motionFade } }
    }
    LatestKey {
        shown: !root.following && !list.atYEnd
        terminalLook: root.look
        objectName: "chat.latest"
        onClicked: root.toEnd(true)
    }
}
