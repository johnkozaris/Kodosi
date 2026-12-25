import CoreGraphics
import Foundation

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
