import CoreGraphics
import Foundation
import KodosiKit

public struct CanvasScreen: Decodable, Equatable, Sendable {
    public let shared: Bool
}

public struct Canvas: Decodable, Equatable, Sendable {
    @OrEmpty public private(set) var items: [CanvasItem]
    public let browser: CanvasBrowser?
    public let screen: CanvasScreen?
    public let desktopRevision: UInt64?
    public let open: CanvasOpen?
    public let change: CanvasOpen?
    @OrEmpty public private(set) var home: String

    public var shown: [CanvasShown] {
        items.map(CanvasShown.item) + (browser.map { [CanvasShown.browser($0)] } ?? []) + (screen == nil ? [] : [.screen])
    }

    public var files: [CanvasItem] {
        items.reversed()
    }

    public var sections: [CanvasSection] {
        (items.isEmpty ? [] : [.files]) + (browser == nil ? [] : [.browser]) + (screen == nil ? [] : [.screen])
    }

    public func shown(_ key: String) -> CanvasShown? {
        shown.first { $0.key == key }
    }

    /// What the runtime's canvas view reads of a canvas.
    var held: JSONValue {
        func mark(_ mark: CanvasOpen) -> JSONValue {
            ["key": .string(mark.key), "at": .uint(mark.at)]
        }
        return ["files": .array(items.map { ["key": .string($0.key), "changed": .uint($0.changed)] }), "screen": .bool(screen != nil),
                "browser": browser.map { JSONValue.uint($0.changed) }, "open": open.map(mark), "change": change.map(mark)]
    }

    public func shown(by tool: DosiTool) -> CanvasShown? {
        guard tool.action == .show, let destination = tool.target?.canvas, let shown = shown(destination.key) else { return nil }
        if case let .item(file) = shown, tool.status != .done || file.missing { return nil }
        return shown
    }

    public func opened(by link: String) -> CanvasShown? {
        let link = Array(link.utf8)
        let home = Array(home.utf8)
        let files = Array(items.map(\.key).joined(separator: "\n").utf8)
        let tabs = Array((browser?.tabs.map(\.url) ?? []).joined(separator: "\n").utf8)
        let key = runtimeAnswer { out, capacity in
            kodosi_canvas_link(
                link, UInt(link.count), home, UInt(home.count), files, UInt(files.count), tabs, UInt(tabs.count), out, capacity,
            )
        }
        return key.flatMap { shown(String(decoding: $0, as: UTF8.self)) }
    }
}

public enum CanvasSection: String, Identifiable, Sendable {
    case files, browser, screen

    public var id: String {
        rawValue
    }
}

public struct CanvasOpen: Decodable, Equatable, Sendable {
    public let key: String
    public let at: UInt64
}

public enum CanvasShown: Equatable, Identifiable, Sendable {
    case item(CanvasItem)
    case browser(CanvasBrowser)
    case screen

    public static let browserKey = "browser"
    public static let screenKey = "screen"

    public var key: String {
        switch self {
        case let .item(item): item.key
        case .browser: Self.browserKey
        case .screen: Self.screenKey
        }
    }

    public var id: String {
        key
    }

    public var changed: UInt64 {
        switch self {
        case let .item(item): item.changed
        case let .browser(browser): browser.changed
        case .screen: 0
        }
    }

    public var section: CanvasSection {
        switch self {
        case .item: .files
        case .browser: .browser
        case .screen: .screen
        }
    }

    /// The start of a question about this thing, with the words a person selected. The runtime
    /// writes it, so that every app asks alike and nothing hidden reaches an agent's terminal.
    public func question(about words: String?) -> String {
        let address = if case let .browser(browser) = self { browser.activeTab?.url ?? "" } else { "" }
        let (key, page, said) = (Array(key.utf8), Array(address.utf8), Array((words ?? "").utf8))
        let asked = runtimeAnswer { out, capacity in
            kodosi_canvas_question(key, UInt(key.count), page, UInt(page.count), said, UInt(said.count), out, capacity)
        }
        return String(decoding: asked ?? Data(), as: UTF8.self)
    }
}

public struct CanvasItem: Decodable, Equatable, Identifiable, Sendable {
    public enum Kind: String, Decodable, Sendable { case page, picture, pdf, document, sheet, presentation }
    public enum View: String, Decodable, Sendable { case docx, xlsx, pptx, pdf, text }

    public let key: String
    /// Where the file is, if it moved.
    private let recoveredPath: String?
    public let name: String
    public let kind: Kind
    @OrEmpty public private(set) var hasPreview: Bool
    public let view: View?
    public let revision: UInt64
    public let bytes: UInt64
    public let changed: UInt64
    @OrEmpty public private(set) var missing: Bool

    public var id: String {
        key
    }

    public var filePath: String {
        recoveredPath ?? key
    }
}

public struct CanvasBrowser: Decodable, Equatable, Sendable {
    public enum State: String, Decodable, Sendable { case starting, awake, asleep }

    public let state: State
    public let changed: UInt64
    @OrEmpty public private(set) var tabs: [BrowserTab]
    public let getting: Int?
    public let doing: BrowserDoing?
    public let highlight: BrowserHighlight?
    public let problem: String?
    @OrEmpty public private(set) var ownSignIns: Bool

    public var activeTab: BrowserTab? {
        tabs.first(where: \.active)
    }

    /// The tabs as the browser's own window lists them, for as long as it has not said so itself.
    public var windowTabs: [BrowserWindow.Tab] {
        tabs.map { BrowserWindow.Tab(id: $0.id, title: $0.title, address: $0.url, active: $0.active, loading: false, blocked: 0) }
    }
}

public struct BrowserTab: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    public let title: String
    public let url: String
    public let active: Bool
}

public struct BrowserDoing: Decodable, Equatable, Sendable {
    public enum Kind: String, Decodable, Sendable { case open, click, type, scroll, read, wait, other }

    public struct Point: Decodable, Equatable, Sendable {
        public let x: Int
        public let y: Int
    }

    public let agent: String
    public let kind: Kind
    public let point: Point?
}

public struct BrowserHighlight: Decodable, Equatable, Sendable {
    public let agent: String
    public let x: Int
    public let y: Int
    public let width: Int
    public let height: Int
    public let at: UInt64
}

public enum CanvasError: LocalizedError, Equatable {
    case unreadable

    public var errorDescription: String? {
        String(localized: "Kodosi got a canvas answer it cannot read.", bundle: .module)
    }
}

enum BrowserMessage: Decodable, Sendable {
    case motion([BrowserWindow.Pointer])
    case snapshot(BrowserWindow, pointers: [BrowserWindow.Pointer], copied: String?, icons: [String: String])

    init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        if container.contains(.motion) {
            self = try .motion(container(.motion))
        } else {
            self = try .snapshot(
                BrowserWindow(from: decoder),
                pointers: container(.pointers), copied: container.ifPresent(.copied), icons: container.orEmpty(.icons),
            )
        }
    }

    private enum CodingKeys: String, CodingKey { case motion, pointers, copied, icons }
}

public struct BrowserWindow: Decodable, Equatable, Sendable {
    public struct Pointer: Decodable, Equatable, Identifiable, Sendable {
        public let viewer: String
        public let person: String
        public let name: String
        public let x: Double
        public let y: Double

        public var id: String {
            viewer
        }
    }

    public struct MenuItem: Decodable, Equatable, Sendable {
        public let label: String
        public let enabled: Bool
        public let chosen: Bool
    }

    public struct Menu: Decodable, Equatable, Sendable {
        public let id: Int
        public let x: Double
        public let y: Double
        public let items: [MenuItem]
        public let context: MenuContext?
    }

    public struct MenuContext: Decodable, Equatable, Sendable {
        public static let copySelection = 0
        public static let copyLink = 1

        public let selection: String
        public let link: String?

        public var words: String? {
            selection.isEmpty ? link : selection
        }
    }

    public enum DialogKind: String, Decodable, Sendable { case alert, confirm, prompt, beforeunload }

    public struct Dialog: Decodable, Equatable, Sendable {
        public let id: String
        public let origin: String
        public let kind: DialogKind
        public let message: String
        public let text: String
    }

    public struct Chooser: Decodable, Equatable, Sendable {
        public let id: String
        public let several: Bool
    }

    public struct Download: Decodable, Equatable, Identifiable, Sendable {
        public let id: String
        private let name: String
        private let path: String
        public let done: Bool

        public var fileName: String {
            done && !path.isEmpty ? HostPath.folderName(path) : name
        }

        public func localFile(in session: RuntimeSession) -> URL? {
            guard session.kind == .local, done, path.hasPrefix("/") else { return nil }
            return URL(filePath: path)
        }
    }

    public struct Adblock: HasEmpty, Sendable {
        public let enabled: Bool
        public let paused: Bool

        public static let empty = Adblock(enabled: true, paused: false)
    }

    public struct Tab: Decodable, Equatable, Identifiable, Sendable {
        public let id: String
        public let title: String
        public let address: String
        public let active: Bool
        public let loading: Bool
        @OrEmpty public private(set) var blocked: Int
    }

    @OrEmpty public private(set) var tabs: [Tab] = []
    public internal(set) var selection: UInt32?
    public private(set) var width = 0
    public private(set) var height = 0
    public private(set) var shape = ""
    public internal(set) var menu: Menu?
    public internal(set) var dialog: Dialog?
    public internal(set) var chooser: Chooser?
    @OrEmpty public private(set) var downloads: [Download] = []
    public private(set) var layer: UInt32?
    @OrEmpty public private(set) var adblock: Adblock = .empty

    public var size: CGSize {
        CGSize(width: width, height: height)
    }
}

public enum BrowserInput: Equatable, Sendable {
    case viewer(ViewerInput)
    case cancelInput
    case open(String)
    case back, forward, reload
    case tab(String)
    case newTab
    case closeTab(String)
    case choose(menu: Int, choice: Int?)
    case paste(menu: Int, text: String)
    case dialog(id: String, accept: Bool, text: String?)
    case files([String], chooser: String)
    case adblock(enabled: Bool, site: Bool)

    var json: JSONValue {
        switch self {
        case let .viewer(input): input.json
        case .cancelInput: ["kind": "cancelInput"]
        case let .open(address): ["kind": "open", "address": .string(address)]
        case .back: ["kind": "back"]
        case .forward: ["kind": "forward"]
        case .reload: ["kind": "reload"]
        case let .tab(id): ["kind": "tab", "id": .string(id)]
        case .newTab: ["kind": "newTab"]
        case let .closeTab(id): ["kind": "closeTab", "id": .string(id)]
        case let .choose(menu, choice): ["kind": "choose", "menu": .int(Int64(menu)), "choice": choice.map { .int(Int64($0)) }]
        case let .paste(menu, text): ["kind": "paste", "menu": .int(Int64(menu)), "text": .string(text)]
        case let .dialog(id, accept, text):
            ["kind": "dialog", "id": .string(id), "accept": .bool(accept), "text": text.map(JSONValue.string)]
        case let .files(paths, chooser): ["kind": "files", "paths": .strings(paths), "chooser": .string(chooser)]
        case let .adblock(enabled, site): ["kind": "adblock", "enabled": .bool(enabled), "site": .bool(site)]
        }
    }
}

public enum BrowserAct: Equatable, Sendable {
    case wake

    var json: JSONValue {
        switch self {
        case .wake: ["do": "wake"]
        }
    }
}
