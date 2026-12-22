import KodosiBridge
import KodosiLinks
import SwiftUI

extension ProseTable {
    var plain: String {
        ([header] + rows).map { $0.map(\.plain).joined(separator: ", ") }.joined(separator: "\n")
    }
}

extension ProseBlock.Mark {
    /// The sign that stands before the words where a list is written as plain lines.
    var plain: String {
        switch self {
        case .bullet, .todo: "• "
        case let .number(number): "\(number). "
        case .done: "✓ "
        }
    }
}

extension [ProseBlock] {
    func lines(code: Color) -> AttributedString {
        var lines = AttributedString()
        for block in self {
            var line: AttributedString
            switch block.body {
            case let .text(runs), let .heading(_, runs): line = runs.marked(code: code)
            case let .code(_, text):
                line = AttributedString(text)
                line.inlinePresentationIntent = .code
            case let .table(table): line = AttributedString(table.plain)
            case .rule: continue
            }
            guard !line.characters.isEmpty else { continue }
            if let mark = block.mark {
                line.insert(AttributedString(mark.plain), at: line.startIndex)
            }
            if !lines.characters.isEmpty {
                lines.append(AttributedString("\n"))
            }
            lines.append(line)
        }
        return lines
    }

    var spoken: String {
        map { block in
            switch block.body {
            case let .text(runs), let .heading(_, runs): runs.plain
            case let .code(_, text): text
            case let .table(table): table.plain
            case .rule: ""
            }
        }
        .filter { !$0.isEmpty }.joined(separator: "\n\n")
    }
}

@MainActor
extension ClickedLink {
    func openFromMessage() -> OpenURLAction.Result {
        guard case let .open(target) = decision else {
            reviewInKeyWindow(from: .terminal)
            return .handled
        }
        #if os(macOS)
            if ExternalOpen.openIfIsolated(target) {
                return .handled
            }
        #endif
        return .systemAction(target)
    }
}

extension ProseRun {
    var target: URL? {
        if let link {
            return URL(string: link)
        }
        return file.map { URL(fromHome: $0) ?? URL(filePath: $0) }
    }
}

extension [ProseRun] {
    func marked(code: Color) -> AttributedString {
        var marked = AttributedString()
        for run in self {
            var part = AttributedString(run.text)
            var intent: InlinePresentationIntent = []
            if run.strong {
                intent.insert(.stronglyEmphasized)
            }
            if run.emphasis {
                intent.insert(.emphasized)
            }
            if run.struck {
                intent.insert(.strikethrough)
            }
            if run.code {
                intent.insert(.code)
                part.backgroundColor = code
            }
            if !intent.isEmpty {
                part.inlinePresentationIntent = intent
            }
            part.link = run.target
            marked.append(part)
        }
        return marked
    }
}
