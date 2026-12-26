import KodosiBridge
import SwiftUI

struct BrowserInputArea {
    @Environment(MyNotes.self) private var notes: MyNotes?
    let feed: BrowserFeed
    let typing: Bool
    let keyRequest: Int
    @Binding var writes: Bool
    let ask: CanvasAsk?
}

#if os(macOS)
    import AppKit

    extension BrowserInputArea: NSViewRepresentable {
        func makeNSView(context _: Context) -> BrowserInputView {
            BrowserInputView(feed: feed)
        }

        func updateNSView(_ view: BrowserInputView, context _: Context) {
            if view.feed !== feed {
                view.show(menu: nil)
                view.feed = feed
            }
            view.ask = ask
            view.notes = notes
            view.keyRequest = keyRequest
            view.writes = { writes = $0 }
            view.show(shape: feed.window.shape)
            view.show(menu: feed.window.menu)
            view.show(dialog: feed.window.dialog)
        }

        static func dismantleNSView(_ view: BrowserInputView, coordinator _: ()) {
            view.interrupt()
            view.show(menu: nil)
        }
    }

    final class BrowserInputView: StreamInputView<BrowserFeed> {
        private static let escape: UInt16 = 53

        var ask: CanvasAsk?
        var notes: MyNotes?
        var writes: (Bool) -> Void = { _ in }
        /// The person used the keys here since the last click.
        private var wrote = false {
            didSet { if wrote != oldValue { writes(wrote) } }
        }

        var keyRequest = 0 {
            didSet {
                guard keyRequest != oldValue, window != nil else { return }
                Task { [weak self] in
                    await Task.yield()
                    self?.window?.makeFirstResponder(self)
                }
            }
        }

        private var shape = ""
        private var asked: String?
        private weak var typedIn: NSResponder?
        private var pageMenu: BrowserWindow.Menu?
        private var shownMenu: NSMenu?

        func show(shape: String) {
            if shape != self.shape {
                self.shape = shape
                window?.invalidateCursorRects(for: self)
            }
        }

        /// A question that someone brings up from the bar takes the keyboard, so their next key cannot go to a chat. The one
        /// they were typing in gets it back.
        func show(dialog: BrowserWindow.Dialog?) {
            guard dialog?.id != asked else { return }
            asked = dialog?.id
            let ours = dialog != nil && feed.questionIsOurs
            guard ours || dialog == nil && typedIn != nil else { return }
            Task { [weak self] in
                await Task.yield()
                guard let self, let window else { return }
                if ours, window.firstResponder !== self {
                    let editor = window.firstResponder as? NSText
                    typedIn = editor?.isFieldEditor == true ? editor?.delegate as? NSResponder : window.firstResponder
                    window.makeFirstResponder(self)
                } else if !ours, window.firstResponder === self {
                    window.makeFirstResponder(typedIn)
                    typedIn = nil
                }
            }
        }

        override func mouseDown(with event: NSEvent) {
            wrote = false
            super.mouseDown(with: event)
        }

        override func resignFirstResponder() -> Bool {
            guard super.resignFirstResponder() else { return false }
            wrote = false
            return true
        }

        override func keyDown(with event: NSEvent) {
            wrote = true
            guard let dialog = feed.window.dialog else {
                super.keyDown(with: event)
                return
            }
            if event.keyCode == Self.escape, !event.isARepeat {
                feed.send(.dialog(id: dialog.id, accept: dialog.kind == .alert, text: nil))
            }
        }

        func show(menu: BrowserWindow.Menu?) {
            guard menu != pageMenu else { return }
            pageMenu = menu
            if let shownMenu {
                shownMenu.cancelTracking()
            } else if let menu {
                Task { [weak self] in self?.pop(menu) }
            }
        }

        private func pop(_ menu: BrowserWindow.Menu) {
            guard menu == pageMenu, shownMenu == nil, window != nil,
                  let place = feed.viewPoint(x: menu.x, y: menu.y, in: bounds.size) else { return }
            presses.releaseButton(on: feed)
            let owner = feed
            let native = native(menu)
            shownMenu = native
            let chose = native.popUp(positioning: native.items.first { $0.state == .on }, at: place, in: self)
            shownMenu = nil
            if owner === feed, menu == pageMenu {
                if !chose {
                    feed.send(.choose(menu: menu.id, choice: nil))
                }
            } else if let next = pageMenu {
                Task { [weak self] in self?.pop(next) }
            }
        }

        private func native(_ menu: BrowserWindow.Menu) -> NSMenu {
            let native = NSMenu()
            native.autoenablesItems = false
            for row in feed.rows(of: menu, ask: ask, notes: notes) {
                switch row {
                case let .item(title, icon, enabled, chosen, run):
                    let entry = MenuAction.item(title, icon: icon, enabled: enabled, run: run)
                    entry.state = chosen ? .on : .off
                    native.addItem(entry)
                case .paste:
                    let paste = MenuAction.item(String(localized: "Paste", bundle: .module),
                                                enabled: NSPasteboard.general.availableType(from: [.string]) != nil)
                    { [weak self, feed] in
                        if self?.feed === feed { feed.paste(Pasteboard.text(), from: menu) }
                    }
                    paste.image = NSImage(systemSymbolName: "doc.on.clipboard", accessibilityDescription: nil)
                    native.addItem(paste)
                case .gap:
                    native.addItem(.separator())
                }
            }
            return native
        }

        private static let cursors: [String: NSCursor] = [
            "pointer": .pointingHand,
            "text": .iBeam,
            "vertical-text": .iBeamCursorForVerticalLayout,
            "crosshair": .crosshair,
            "cell": .crosshair,
            "context-menu": .contextualMenu,
            "alias": .dragLink,
            "copy": .dragCopy,
            "grab": .openHand,
            "grabbing": .closedHand,
            "not-allowed": .operationNotAllowed,
            "col-resize": .columnResize,
            "ew-resize": .columnResize,
            "w-resize": .columnResize(directions: .left),
            "e-resize": .columnResize(directions: .right),
            "row-resize": .rowResize,
            "ns-resize": .rowResize,
            "n-resize": .rowResize(directions: .up),
            "s-resize": .rowResize(directions: .down),
            "ne-resize": .frameResize(position: .topRight, directions: .all),
            "nesw-resize": .frameResize(position: .topRight, directions: .all),
            "nw-resize": .frameResize(position: .topLeft, directions: .all),
            "nwse-resize": .frameResize(position: .topLeft, directions: .all),
            "se-resize": .frameResize(position: .bottomRight, directions: .all),
            "sw-resize": .frameResize(position: .bottomLeft, directions: .all),
            "zoom-in": .zoomIn,
            "zoom-out": .zoomOut,
        ]

        override func resetCursorRects() {
            addCursorRect(bounds, cursor: Self.cursors[feed.window.shape] ?? .arrow)
        }

        override func updateTrackingAreas() {
            super.updateTrackingAreas()
            for area in trackingAreas {
                removeTrackingArea(area)
            }
            addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .activeInKeyWindow, .inVisibleRect], owner: self))
        }

        @objc func copy(_: Any?) {
            feed.strike("KeyC", typed: "c", modifiers: .meta)
        }

        @objc func cut(_: Any?) {
            feed.strike("KeyX", typed: "x", modifiers: .meta)
        }

        override func selectAll(_: Any?) {
            feed.strike("KeyA", typed: "a", modifiers: .meta)
        }
    }

    @MainActor
    private final class MenuAction: NSObject {
        private let run: () -> Void

        private init(_ run: @escaping () -> Void) {
            self.run = run
        }

        @objc private func choose() {
            run()
        }

        static func item(_ title: String, icon: KodosiIcon? = nil, enabled: Bool = true, run: @escaping () -> Void) -> NSMenuItem {
            let action = MenuAction(run)
            let item = NSMenuItem(title: title, action: #selector(choose), keyEquivalent: "")
            item.image = icon.flatMap { NSImage(symbolName: $0.name, bundle: .module, variableValue: 1) }
            item.target = action
            item.representedObject = action
            item.isEnabled = enabled
            return item
        }
    }

#else
    extension BrowserInputArea: UIViewRepresentable {
        func makeUIView(context _: Context) -> TouchInputView {
            TouchInputView(target: feed)
        }

        func updateUIView(_ view: TouchInputView, context _: Context) {
            view.target = feed
            view.wantsKeyboard(typing)
        }

        static func dismantleUIView(_ view: TouchInputView, coordinator _: ()) {
            view.interrupt()
        }
    }
#endif
