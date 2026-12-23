import Foundation
import KodosiBridge

/// A row of the menu that a page shows: a list to choose from, or what can be done at the place that was pressed.
@MainActor
enum BrowserMenuRow {
    case item(title: String, icon: KodosiIcon? = nil, enabled: Bool = true, chosen: Bool = false, run: () -> Void)
    /// Each app pastes its own way: the iPhone only gives the words to a key of the system.
    case paste
    case gap
}

extension BrowserFeed {
    func rows(of menu: BrowserWindow.Menu, ask: CanvasAsk?, notes: MyNotes?) -> [BrowserMenuRow] {
        let choose = { [self] (choice: Int?) in send(.choose(menu: menu.id, choice: choice)) }
        guard let context = menu.context else {
            return menu.items.enumerated().map { index, item in
                .item(title: item.label, enabled: item.enabled, chosen: item.chosen) { choose(index) }
            }
        }
        let selected = !context.selection.isEmpty
        let notes = notes?.notebook == nil ? nil : notes
        var rows = [BrowserMenuRow.item(title: String(localized: "Copy", bundle: .module), icon: .copy, enabled: selected) {
            choose(BrowserWindow.MenuContext.copySelection)
        }]
        if context.link != nil {
            rows.append(.item(title: String(localized: "Copy Link", bundle: .module), icon: .link) {
                choose(BrowserWindow.MenuContext.copyLink)
            })
        }
        rows.append(.paste)
        if ask != nil || notes != nil { rows.append(.gap) }
        if let ask {
            rows.append(.item(title: ask.title, icon: .messageAgent) {
                choose(nil)
                ask.send(context.words)
            })
        }
        if let notes {
            rows.append(.item(title: String(localized: "Save to Notes", bundle: .module), icon: .notes, enabled: selected) {
                choose(nil)
                notes.add(context.selection)
            })
        }
        return rows
    }
}
