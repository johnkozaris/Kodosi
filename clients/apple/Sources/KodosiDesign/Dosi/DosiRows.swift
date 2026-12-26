import Foundation
import KodosiBridge

/// One line of Dosi's thread: a thing that was said, a run of work, or the time between two talks.
struct DosiRow: Identifiable, Equatable {
    enum Kind: Equatable {
        case divider(String)
        case item(DosiItem)
        case work([DosiItem], DosiRowPlan.Work)
        case file(DosiItem, name: String, steps: [DosiItem])
        case footer(text: String, itemId: String)
    }

    let id: String
    let kind: Kind
    let startsTurn: Bool
    /// Dosi's canvas on the computer of this line.
    var canvas: String?

    var computer: String? {
        switch kind {
        case .divider, .footer: nil
        case let .item(item): item.computer
        case let .work(items, _): items.first?.computer
        case let .file(item, _, _): item.computer
        }
    }

    @MainActor func matches(_ query: String, in dosi: DosiStore?) -> [FindHit] {
        switch kind {
        case .divider, .footer:
            return []
        case let .item(item):
            if Self.itemMatches(item, query: query, in: dosi) {
                return [FindHit(row: id, target: item.id)]
            }
            guard case let .person(_, note?, _) = item.body, note.text.localizedCaseInsensitiveContains(query) else { return [] }
            return [FindHit(row: id, target: FromNoteLine.target(in: item.id))]
        case let .work(items, _):
            return items.compactMap { Self.itemMatches($0, query: query, in: dosi) ? FindHit(row: id, target: $0.id) : nil }
        case let .file(_, name, items):
            let matched = items.compactMap { Self.itemMatches($0, query: query, in: dosi) ? FindHit(row: id, target: $0.id) : nil }
            if !matched.isEmpty {
                return matched
            }
            return name.localizedCaseInsensitiveContains(query) ? [FindHit(row: id, target: id)] : []
        }
    }

    @MainActor private static func itemMatches(_ item: DosiItem, query: String, in dosi: DosiStore?) -> Bool {
        let words: [String] = switch item.body {
        case let .person(text, note, attachments): [text, note?.name ?? ""] + attachments.map(\.name)
        case let .text(text, _), let .reasoning(text, _, _): [dosi?.writing(item.id)?.text ?? text]
        case let .tool(tool): [tool.target?.value, tool.text, tool.output].compactMap(\.self)
        case let .notice(notice): [notice.text ?? ""]
        case let .question(question): [question.question] + question.options + (question.answer ?? [])
        }
        return words.contains { $0.localizedCaseInsensitiveContains(query) }
    }

    @MainActor static func visible(in dosi: DosiStore) -> [DosiRow] {
        let items = dosi.items
        let now = Date.now
        let calendar = Calendar.current
        var result: [DosiRow] = []
        var shownDivider: String?
        // The thread can begin in the middle of what the runtime has. Its earlier lines come with their items.
        let places = Dictionary(uniqueKeysWithValues: items.enumerated().map { ($1.id, $0) })
        for line in dosi.rows {
            let held = line.items.compactMap { places[$0] }.map { items[$0] }
            guard let item = held.first else { continue }
            if let start = line.start.flatMap({ places[$0] }) {
                let previous = start > 0 ? items[start - 1] : nil
                if let label = divider(after: previous, before: items[start], now: now, calendar: calendar), label != shownDivider {
                    result.append(DosiRow(id: "divider.\(items[start].id)", kind: .divider(label), startsTurn: false))
                    shownDivider = label
                }
            }
            let starts = line.start != nil
            switch line.kind {
            case .item:
                result.append(DosiRow(id: item.id, kind: .item(item), startsTurn: starts, canvas: line.canvas))
            case .work:
                guard let work = line.work else { continue }
                result.append(DosiRow(id: "work.\(item.id)", kind: .work(held, work), startsTurn: starts, canvas: line.canvas))
            case .file:
                let kind = Kind.file(item, name: line.place(of: item)?.name ?? "", steps: held)
                result.append(DosiRow(id: item.id, kind: kind, startsTurn: starts, canvas: line.canvas))
            case .footer:
                if case let .text(text, _) = item.body {
                    result.append(DosiRow(id: "foot.\(item.id)", kind: .footer(text: text, itemId: item.id), startsTurn: false))
                }
            }
        }
        return result
    }

    private static func label(_ date: Date, now: Date, calendar: Calendar) -> String {
        if calendar.isDate(date, inSameDayAs: now) {
            let hour = calendar.component(.hour, from: date)
            if hour < 12 {
                return String(localized: "this morning", bundle: .module)
            }
            return hour < 17 ? String(localized: "this afternoon", bundle: .module) : String(localized: "this evening", bundle: .module)
        }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(date, inSameDayAs: yesterday) {
            return String(localized: "yesterday", bundle: .module)
        }
        if let days = calendar.dateComponents([.day], from: date, to: now).day, days < 7 {
            let weekday = date.formatted(.dateTime.weekday(.wide))
            return Locale.current.language.languageCode == .english ? weekday.lowercased() : weekday
        }
        return date.formatted(.dateTime.day().month(.abbreviated))
    }

    private static func divider(after previous: DosiItem?, before item: DosiItem, now: Date, calendar: Calendar) -> String? {
        if let previous, calendar.isDate(item.date, inSameDayAs: previous.date), item.date.timeIntervalSince(previous.date) < 3600 {
            return nil
        }
        return label(item.date, now: now, calendar: calendar)
    }
}
