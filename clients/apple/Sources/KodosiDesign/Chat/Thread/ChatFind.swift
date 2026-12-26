import KodosiBridge
import SwiftUI

@MainActor
extension FindHit {
    func matches(_ query: String, in chat: SessionChat) -> Bool {
        guard !matchesLabel, let writing = chat.writing(target) else { return true }
        return writing.text.localizedCaseInsensitiveContains(query)
    }
}

extension ChatRow {
    func findCandidates(_ query: String, streaming: Bool) -> [FindHit] {
        let one = [FindHit(row: id, target: id)]
        func contains(_ text: String) -> Bool {
            text.localizedCaseInsensitiveContains(query)
        }
        func trailHits(_ items: [ChatItem]) -> [FindHit] {
            items.compactMap { item in
                switch item.body {
                case let .tool(tool):
                    if case let .change(files)? = tool.detail {
                        let found = files.first { file in
                            contains(file.path) || (file.display.map(contains) ?? false) || file.lines.contains { contains($0.text) }
                        }
                        guard found != nil || contains(tool.name) || contains(tool.target) else { return nil }
                        return FindHit(row: id, target: item.id, filePath: found?.path)
                    }
                    if streaming, tool.liveText != nil {
                        let header = if case let .command(command, _, _)? = tool.detail {
                            command
                        } else {
                            ""
                        }
                        let label = contains(tool.name) || contains(tool.target) || contains(header)
                        return FindHit(row: id, target: item.id, matchesLabel: label)
                    }
                    return tool.searchWords.contains(where: contains) ? FindHit(row: id, target: item.id) : nil
                case let .reasoning(text, live):
                    return streaming && live || contains(text) ? FindHit(row: id, target: item.id) : nil
                default:
                    return nil
                }
            }
        }
        switch kind {
        case let .person(said, _):
            let relayWords = said.relay.map { [$0.person, $0.agentLabel, $0.session, $0.project] } ?? []
            let shown = [said.text, said.fromNote?.name ?? ""] + said.files.map(\.name) + relayWords
            if shown.contains(where: contains) { return one }
            return contains(said.fromNote?.text ?? "") ? [FindHit(row: id, target: FromNoteLine.target(in: id))] : []
        case let .answer(text, live, _), let .plan(text, live, _):
            return streaming && live || contains(text) ? one : []
        case let .reasoning(text): return streaming || contains(text) ? one : []
        case let .pictures(_, text): return contains(text) ? one : []
        case let .work(items, _): return trailHits(items)
        case let .canvasFile(_, name): return contains(name) ? one : []
        case let .sources(values): return values.contains { contains($0.label) || contains($0.url) } ? one : []
        case let .note(.recap(text)): return contains(text) ? one : []
        case let .note(.failed(error, text)): return contains(error) || contains(text) ? one : []
        default: return []
        }
    }
}

private extension ChatTool {
    var searchWords: [String] {
        let fields: [String] = switch detail {
        case let .command(command, output, _): [command, output]
        case let .output(text), let .plan(text): [text]
        case let .question(questions, answers): questions.map(\.question) + answers
        case let .agent(name, _, doing, said, children): [name, doing?.target ?? "", said] + children.flatMap { [$0.name, $0.model, $0.text] }
        case let .mcp(call): [call.server, call.tool, call.input, call.output, call.error]
        case .change, nil: []
        }
        return [name, target] + fields
    }
}
