import AppKit
import KodosiDesign
import SwiftUI

struct KeyChord: Codable, Hashable {
    struct Modifiers: OptionSet, Codable, Hashable {
        let rawValue: Int

        static let control = Modifiers(rawValue: 1)
        static let option = Modifiers(rawValue: 2)
        static let shift = Modifiers(rawValue: 4)
        static let command = Modifiers(rawValue: 8)
    }

    private static let namedKeys: [UInt16: String] = [
        36: "↩", 76: "↩", 48: "⇥", 49: "␣", 51: "⌫", 53: "⎋", 115: "↖", 116: "⇞", 117: "⌦", 119: "↘", 121: "⇟",
        123: "←", 124: "→", 125: "↓", 126: "↑", 122: "F1", 120: "F2", 99: "F3", 118: "F4", 96: "F5", 97: "F6",
        98: "F7", 100: "F8", 101: "F9", 109: "F10", 103: "F11", 111: "F12",
        18: "1", 19: "2", 20: "3", 21: "4", 23: "5", 22: "6", 26: "7", 28: "8", 25: "9", 29: "0",
    ]

    var key: String
    var modifiers: Modifiers

    init(_ key: String, _ modifiers: Modifiers = .command) {
        self.key = key
        self.modifiers = modifiers
    }

    init?(event: NSEvent) {
        let flags = event.modifierFlags
        modifiers = []
        let pairs: [(NSEvent.ModifierFlags, Modifiers)] = [(.control, .control), (.option, .option), (.shift, .shift), (.command, .command)]
        for (flag, modifier) in pairs where flags.contains(flag) {
            modifiers.insert(modifier)
        }
        if let named = Self.namedKeys[event.keyCode] {
            key = named
        } else if let text = event.characters(byApplyingModifiers: []), !text.isEmpty {
            key = text.lowercased()
        } else {
            return nil
        }
    }

    var canBeShortcut: Bool {
        !modifiers.isDisjoint(with: [.command, .control, .option]) || key.count > 1 && key.hasPrefix("F")
    }

    var label: String {
        let marks = [(Modifiers.control, "⌃"), (.option, "⌥"), (.shift, "⇧"), (.command, "⌘")]
        return marks.filter { modifiers.contains($0.0) }.map(\.1).joined() + key.uppercased()
    }

    var keyboardShortcut: KeyboardShortcut? {
        let equivalent: KeyEquivalent? = switch key {
        case "↩": .return
        case "⇥": .tab
        case "␣": .space
        case "⌫": .delete
        case "⎋": .escape
        case "↖": .home
        case "↘": .end
        case "⇞": .pageUp
        case "⇟": .pageDown
        case "⌦": .deleteForward
        case "←": .leftArrow
        case "→": .rightArrow
        case "↑": .upArrow
        case "↓": .downArrow
        default: key.count == 1 ? key.first.map { KeyEquivalent($0) } : nil
        }
        var eventModifiers: EventModifiers = []
        let pairs: [(Modifiers, EventModifiers)] = [(.control, .control), (.option, .option), (.shift, .shift), (.command, .command)]
        for (modifier, mark) in pairs where modifiers.contains(modifier) {
            eventModifiers.insert(mark)
        }
        return equivalent.map { KeyboardShortcut($0, modifiers: eventModifiers) }
    }
}

/// Every command of the app, in the order of the Shortcuts list. The menu bar, Go to and the keys all name a case here.
enum AppShortcut: String, CaseIterable, Identifiable {
    case newTerminal, sameAgent, quickTerminal, resume, close, minimize, zoom, details, share
    case findInChat, recordMeeting, face, canvas, canvasFiles, canvasBrowser
    case previousTerminal, nextTerminal, leftTerminal, rightTerminal, upTerminal, downTerminal, numberedTerminal, layout
    case goTo, newProject, sidebar, dosi, stopDosi, notes, machines, friends, settings, fullScreen

    enum Group: CaseIterable {
        case session, moving, app

        /// The group's name, as the menu bar gives it.
        var title: LocalizedStringKey {
            switch self {
            case .session: "Session"
            case .moving: "Navigate"
            case .app: "Kodosi"
            }
        }
    }

    struct PaletteRow {
        let title: String
        let symbol: KodosiIcon
        let tint: Color
    }

    var id: String {
        rawValue
    }

    var group: Group {
        switch self {
        case .newTerminal, .sameAgent, .quickTerminal, .resume, .close, .minimize, .zoom, .details, .share,
             .findInChat, .recordMeeting, .face, .canvas, .canvasFiles, .canvasBrowser: .session
        case .previousTerminal, .nextTerminal, .leftTerminal, .rightTerminal, .upTerminal, .downTerminal,
             .numberedTerminal, .layout: .moving
        case .goTo, .newProject, .sidebar, .dosi, .stopDosi, .notes, .machines, .friends, .settings, .fullScreen: .app
        }
    }

    /// A command of the sessions on the stage. Its key does nothing where the stage is not in front.
    /// Find in chat is not one: where no chat takes it, Notes and other views keep their own ⌘F.
    var actsOnStage: Bool {
        switch self {
        case .minimize, .zoom, .details, .share, .recordMeeting, .face, .canvas, .canvasFiles, .canvasBrowser,
             .previousTerminal, .nextTerminal, .numberedTerminal, .leftTerminal, .rightTerminal, .upTerminal, .downTerminal: true
        default: false
        }
    }

    /// The keyboard goes to another view or field with it, so the very next key is for that one.
    var movesKeys: Bool {
        switch self {
        case .previousTerminal, .nextTerminal, .numberedTerminal, .leftTerminal, .rightTerminal, .upTerminal, .downTerminal,
             .newTerminal, .sameAgent, .quickTerminal, .face, .goTo, .newProject, .dosi: true
        default: false
        }
    }

    /// A command that opens a sheet or a new session over what is there.
    var opensOver: Bool {
        switch self {
        case .newTerminal, .sameAgent, .quickTerminal, .resume, .goTo, .newProject, .machines: true
        default: false
        }
    }

    var title: String {
        switch self {
        case .newTerminal: String(localized: "New Session")
        case .sameAgent: String(localized: "Same Agent")
        case .quickTerminal: String(localized: "Quick Terminal")
        case .resume: String(localized: "Resume a Conversation")
        case .close: String(localized: "Close Session")
        case .minimize: String(localized: "Minimize")
        case .zoom: String(localized: "Zoom")
        case .details: String(localized: "Details")
        case .share: String(localized: "Share")
        case .findInChat: String(localized: "Find in Chat")
        case .recordMeeting: String(localized: "Record Meeting")
        case .face: String(localized: "Chat or Terminal")
        case .canvas: String(localized: "Show or Hide Canvas")
        case .canvasFiles: String(localized: "Files on the Canvas")
        case .canvasBrowser: String(localized: "Browser on the Canvas")
        case .previousTerminal: String(localized: "Previous Session")
        case .nextTerminal: String(localized: "Next Session")
        case .leftTerminal: String(localized: "Session on the Left")
        case .rightTerminal: String(localized: "Session on the Right")
        case .upTerminal: String(localized: "Session Above")
        case .downTerminal: String(localized: "Session Below")
        case .numberedTerminal: String(localized: "Session 1 to 9")
        case .layout: String(localized: "Single or Grid View")
        case .goTo: String(localized: "Go to")
        case .newProject: String(localized: "New Project")
        case .sidebar: String(localized: "Show or Hide Sidebar")
        case .dosi: String(localized: "Dosi")
        case .stopDosi: String(localized: "Stop Dosi")
        case .notes: String(localized: "Notes")
        case .machines: String(localized: "Machines")
        case .friends: String(localized: "Friends")
        case .settings: String(localized: "Settings")
        case .fullScreen: String(localized: "Full Screen")
        }
    }

    /// The title in the menu bar, where a command that asks for more before it acts ends in an ellipsis.
    var menuTitle: String {
        switch self {
        case .resume: String(localized: "Resume a Conversation…")
        case .share: String(localized: "Share…")
        case .recordMeeting: String(localized: "Record Meeting…")
        case .goTo: String(localized: "Go to…")
        case .newProject: String(localized: "New Project…")
        case .settings: String(localized: "Settings…")
        default: title
        }
    }

    /// The row of a command that Go to offers under Actions.
    var palette: PaletteRow? {
        switch self {
        case .newTerminal: PaletteRow(title: String(localized: "New session"), symbol: .add, tint: TileTint.orange)
        case .quickTerminal: PaletteRow(title: String(localized: "Quick terminal"), symbol: .terminal, tint: TileTint.orange)
        case .resume: PaletteRow(title: String(localized: "Resume a conversation"), symbol: .history, tint: TileTint.amber)
        case .newProject: PaletteRow(title: String(localized: "New project"), symbol: .add, tint: TileTint.purple)
        case .notes: PaletteRow(title: String(localized: "Notes"), symbol: .notes, tint: TileTint.amber)
        case .machines: PaletteRow(title: String(localized: "Machines"), symbol: .machines, tint: TileTint.teal)
        case .friends: PaletteRow(title: String(localized: "Friends"), symbol: .friends, tint: TileTint.blue)
        case .settings: PaletteRow(title: String(localized: "Settings"), symbol: .settings, tint: TileTint.graphite)
        default: nil
        }
    }

    var defaults: [KeyChord] {
        switch self {
        case .newTerminal: [KeyChord("n")]
        case .sameAgent: [KeyChord("t")]
        case .quickTerminal: [KeyChord("d"), KeyChord("d", [.shift, .command])]
        case .resume: [KeyChord("n", [.shift, .command])]
        case .close: [KeyChord("w")]
        case .minimize: [KeyChord("w", [.shift, .command])]
        case .zoom: [KeyChord("f", [.shift, .command]), KeyChord("↩", [.shift, .command])]
        case .details: [KeyChord("i")]
        case .share: [KeyChord("s", [.shift, .command])]
        case .findInChat: [KeyChord("f")]
        case .face: [KeyChord("c", [.option, .command])]
        case .canvas: [KeyChord("b", [.option, .command])]
        case .previousTerminal: [KeyChord("[", [.shift, .command]), KeyChord("["), KeyChord("⇥", [.control, .shift])]
        case .nextTerminal: [KeyChord("]", [.shift, .command]), KeyChord("]"), KeyChord("⇥", .control)]
        case .leftTerminal: [KeyChord("←", [.option, .command])]
        case .rightTerminal: [KeyChord("→", [.option, .command])]
        case .upTerminal: [KeyChord("↑", [.option, .command])]
        case .downTerminal: [KeyChord("↓", [.option, .command])]
        case .numberedTerminal: [KeyChord("1")]
        case .layout: [KeyChord("g", [.option, .command])]
        case .goTo: [KeyChord("k")]
        case .sidebar: [KeyChord("b")]
        case .dosi: [KeyChord("j")]
        case .stopDosi: [KeyChord(".")]
        case .notes: [KeyChord("p")]
        case .settings: [KeyChord(",")]
        case .fullScreen: [KeyChord("f", [.control, .command]), KeyChord("↩")]
        case .recordMeeting, .canvasFiles, .canvasBrowser, .newProject, .machines, .friends: []
        }
    }

    func label(of chord: KeyChord) -> String {
        self == .numberedTerminal ? chord.label + "–9" : chord.label
    }
}

struct ShortcutTable: Codable, Equatable {
    private var changed: [AppShortcut.RawValue: [KeyChord]] = [:]

    var isChanged: Bool {
        !changed.isEmpty
    }

    /// The keys of a command. A key the person gave to another command is no longer a default of this one.
    func keys(for action: AppShortcut) -> [KeyChord] {
        if let chosen = changed[action.rawValue] {
            return chosen
        }
        let taken = Set(changed.values.joined())
        return action.defaults.filter { !taken.contains($0) }
    }

    func match(_ chord: KeyChord) -> (action: AppShortcut, number: Int?)? {
        if let action = AppShortcut.allCases.first(where: { $0 != .numberedTerminal && keys(for: $0).contains(chord) }) {
            return (action, nil)
        }
        guard let number = Int(chord.key), (1 ... 9).contains(number),
              keys(for: .numberedTerminal).contains(where: { $0.modifiers == chord.modifiers })
        else { return nil }
        return (.numberedTerminal, number)
    }

    @discardableResult
    mutating func bind(_ chord: KeyChord, to action: AppShortcut, replacing old: KeyChord? = nil) -> AppShortcut? {
        var chord = chord
        if action == .numberedTerminal {
            chord.key = "1"
        }
        let holder = AppShortcut.allCases.first { $0 != action && keys(for: $0).contains(chord) }
        if let holder {
            set(keys(for: holder).filter { $0 != chord }, for: holder)
        }
        var chords = keys(for: action)
        if let old, let index = chords.firstIndex(of: old) {
            chords[index] = chord
        } else if !chords.contains(chord) {
            chords.append(chord)
        }
        var seen = Set<KeyChord>()
        set(chords.filter { seen.insert($0).inserted }, for: action)
        return holder
    }

    mutating func remove(_ chord: KeyChord, from action: AppShortcut) {
        set(keys(for: action).filter { $0 != chord }, for: action)
    }

    private mutating func set(_ chords: [KeyChord], for action: AppShortcut) {
        changed[action.rawValue] = chords == action.defaults ? nil : chords
    }
}
