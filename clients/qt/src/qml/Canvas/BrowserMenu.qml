pragma ComponentBehavior: Bound

import Kodosi 1.0
import Kodosi.Models 1.0 as Models

/// The menu that the page or a list in it asks for.
KMenu {
    id: root

    required property Models.BrowserVideo feed
    property string askTitle: ""
    readonly property var list: feed.window.menu || null
    readonly property var context: list ? list.context || null : null
    readonly property string shown: list ? JSON.stringify(list) : ""

    signal asking(string words)
    signal marking()

    function choose(choice: var): void {
        feed.step(choice === undefined ? { kind: "choose", menu: list.id } : { kind: "choose", menu: list.id, choice: choice });
    }

    onShownChanged: {
        if (!list) {
            close();
            return;
        }
        const at = feed.viewPoint(list.x, list.y);
        popup(feed, at ? at.x : feed.width / 2, at ? at.y : feed.height / 3);
        currentIndex = (list.items || []).findIndex(item => item.chosen);
    }
    onClosed: {
        if (list)
            choose();
    }

    MenuItems {
        menu: root
        model: root.list ? root.list.items : []

        KMenuItem {
            required property var modelData
            required property int index

            text: modelData.label
            enabled: modelData.enabled
            iconName: modelData.chosen ? "check" : ""
            onTriggered: root.choose(index)
        }
    }
    KMenuItem {
        text: qsTr("Copy")
        iconName: "copy"
        visible: !!root.context
        enabled: !!root.context && root.context.selection.length > 0
        onTriggered: root.choose(0)
    }
    KMenuItem {
        text: qsTr("Copy link")
        iconName: "link"
        visible: !!root.context && !!root.context.link
        onTriggered: root.choose(1)
    }
    KMenuItem {
        text: qsTr("Paste")
        iconName: "paste"
        visible: !!root.context
        onTriggered: root.feed.paste(root.list.id)
    }
    KMenuSeparator { visible: ask.visible || save.visible }
    KMenuItem {
        id: ask

        text: root.askTitle
        iconName: "message-agent"
        visible: !!root.context && root.askTitle.length > 0
        onTriggered: {
            const words = root.context.selection || root.context.link || "";
            root.choose();
            root.asking(words);
        }
    }
    KMenuItem {
        text: qsTr("Mark up")
        iconName: "edit"
        visible: ask.visible
        onTriggered: {
            root.choose();
            root.marking();
        }
    }
    KMenuItem {
        id: save

        text: qsTr("Save to Notes")
        iconName: "notes"
        visible: !!root.context && Models.Notes.open
        enabled: !!root.context && root.context.selection.length > 0
        onTriggered: {
            const words = root.context.selection;
            root.choose();
            Models.Notes.add(words);
        }
    }
}
