import KodosiBridge

struct ChatRow: Identifiable, Equatable {
    enum Kind: Equatable {
        case person(ChatSaid, by: ChatPerson?)
        case answer(text: String, live: Bool, end: ChatEnd?)
        /// A thought while it is written. Afterwards it folds into the work around it.
        case reasoning(text: String)
        case canvasFile(key: String, name: String)
        case sources([ChatSource])
        case plan(text: String, live: Bool, end: ChatEnd?)
        case work([ChatItem], ChatTrail)
        case pictures([ChatPicture], text: String)
        case end(ChatEnd, words: String? = nil)
        case note(ChatNote)
    }

    let id: String
    let kind: Kind
    let at: UInt64

    static func rows(_ plan: [ChatRowPlan], items: [ChatItem], starting: ChatQueued?) -> [ChatRow] {
        var rows = plan.compactMap { row($0, in: items) }
        if let starting {
            rows.append(ChatRow(id: starting.id, kind: .person(starting.said, by: starting.by), at: 0))
        }
        return rows
    }

    private static func row(_ line: ChatRowPlan, in items: [ChatItem]) -> ChatRow? {
        guard items.indices.contains(line.item) else { return nil }
        let item = items[line.item]
        func members() -> [ChatItem] {
            var group = [item]
            for span in line.rest ?? [] where span.start >= 0 && span.start < span.end && span.end <= items.count {
                group.append(contentsOf: items[span.start ..< span.end])
            }
            return group
        }
        if let work = line.work {
            return ChatRow(id: "work.\(item.id)", kind: .work(members(), work), at: item.at)
        }
        let kind: Kind
        switch item.body {
        case let .person(said, by): kind = .person(said, by: by)
        case let .note(note): kind = .note(note)
        case let .reasoning(text, _): kind = .reasoning(text: text)
        case let .canvasFile(key, name): kind = .canvasFile(key: key, name: name)
        case let .pictures(pictures, text): kind = .pictures(pictures, text: text)
        case .sources:
            kind = .sources(members().flatMap { member -> [ChatSource] in
                if case let .sources(sources) = member.body { return sources }
                return []
            })
        case .turn:
            guard let end = line.end else { return nil }
            kind = .end(end)
        case .text, .tool:
            let words: String
            if case let .text(text, _) = item.body {
                words = text
                kind = .answer(text: text, live: line.live == true, end: line.end)
            } else if case let .tool(tool) = item.body, case let .plan(text)? = tool.detail {
                words = text
                kind = .plan(text: text, live: line.live == true, end: line.end)
            } else {
                return nil
            }
            if let end = line.end, end.separate {
                return ChatRow(id: "foot.\(item.id)", kind: .end(end, words: words), at: item.at)
            }
        }
        return ChatRow(id: item.id, kind: kind, at: item.at)
    }
}

extension [ChatItem] {
    var tools: [ChatTool] {
        compactMap { item in
            if case let .tool(tool) = item.body { return tool }
            return nil
        }
    }
}
