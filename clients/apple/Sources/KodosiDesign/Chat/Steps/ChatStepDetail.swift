import KodosiBridge
import SwiftUI

struct ChatStepDetail: View {
    @Environment(\.theme) private var theme
    let tool: ChatTool
    let writing: ChatWriting?

    static func shows(_ tool: ChatTool) -> Bool {
        guard tool.detailPictures.isEmpty else { return true }
        switch tool.detail {
        case let .command(command, output, background): return !output.isEmpty || background || command != tool.target
        case .change, .plan, .agent, .mcp: return true
        case let .output(text): return !text.isEmpty
        case let .question(questions, _): return !questions.isEmpty
        case nil: return false
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            detail
            if !tool.detailPictures.isEmpty {
                ChatStepPictures(pictures: tool.detailPictures)
            }
        }
    }

    @ContentBuilder
    private var detail: some View {
        switch tool.detail {
        case let .command(command, output, background):
            CommandDetail(command: command, output: output, background: background, target: tool.target, writing: writing)
        case let .change(files):
            ChangeDetail(files: files)
        case let .output(text):
            CodeTile(text: "", output: text)
        case let .mcp(call):
            McpDetail(call: call)
        case let .question(questions, answers):
            QuestionDetail(questions: questions, answers: answers)
        case let .plan(text):
            AgentProse(text: text, live: writing != nil, writing: writing)
                .padding(12).frame(maxWidth: .infinity, alignment: .leading)
                .raised(Radius.lg, fill: theme.colors.raised)
        case let .agent(name, steps, doing, said, children):
            AgentDetail(name: name, steps: steps, doing: doing, said: said, children: children)
        case nil:
            EmptyView()
        }
    }
}

private struct CommandDetail: View {
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    let command: String
    let output: String
    let background: Bool
    let target: String
    let writing: ChatWriting?

    var body: some View {
        let preview = onScreen ? writing?.text ?? output : output
        VStack(alignment: .leading, spacing: 6) {
            if command != target || !preview.isEmpty {
                CodeTile(text: command, output: preview)
            }
            if background {
                Label { Text("in the background", bundle: .module) } icon: { Image(icon: .sync) }
                    .appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
            }
        }
    }
}

private struct ChangeDetail: View {
    @Environment(\.theme) private var theme
    let files: [ChatFileChange]

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(files.enumerated()), id: \.offset) { _, file in
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        Text(verbatim: HostPath.folderName(file.path)).foregroundStyle(theme.colors.inkMuted).lineLimit(1)
                        ChangeCount(added: file.added, removed: file.removed)
                    }
                    .appTextStyle(.monoCaption)
                    .help(file.path)
                    ChangeLines(lines: file.lines, most: ChangedFileEntry.maxShownLines)
                }
            }
        }
    }
}

private struct McpDetail: View {
    @Environment(\.theme) private var theme
    let call: ChatMCP

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            if !call.input.isEmpty {
                Text("Arguments", bundle: .module).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                CodeTile(text: call.input)
            }
            if !call.output.isEmpty {
                Text("Result", bundle: .module).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                CodeTile(text: "", output: call.output)
            }
            if !call.error.isEmpty {
                Text(verbatim: call.error).appTextStyle(.footnote).foregroundStyle(theme.colors.danger).textSelection(.enabled)
            }
            if let ms = call.ms {
                Text(verbatim: ms < 1000 ? "\(ms) ms" : ChatWords.duration(ms))
                    .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
            }
        }
    }
}

private struct QuestionDetail: View {
    @Environment(\.theme) private var theme
    let questions: [ChatQuestion]
    let answers: [String]

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(questions.indices, id: \.self) { index in
                VStack(alignment: .leading, spacing: 2) {
                    Text(questions[index].question).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    if index < answers.count {
                        Text(answers[index]).appTextStyle(.footnote).fontWeight(.semibold).foregroundStyle(theme.colors.ink)
                    }
                }
            }
        }
        .textSelection(.enabled)
    }
}

private struct AgentDetail: View {
    @Environment(\.theme) private var theme
    let name: String
    let steps: Int
    let doing: ChatStep?
    let said: String
    let children: [ChatChild]

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if steps > 0 || children.isEmpty {
                HStack(spacing: 6) {
                    if !name.isEmpty {
                        Text(verbatim: name).appTextStyle(.footnote).fontWeight(.semibold).foregroundStyle(theme.colors.ink)
                    }
                    Text("\(steps) steps", bundle: .module).appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
                }
            }
            if let doing {
                HStack(spacing: 6) {
                    StepSymbol(kind: doing.kind)
                    Text(verbatim: doing.target).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkMuted)
                        .lineLimit(1).truncationMode(.middle)
                }
            }
            if !said.isEmpty {
                AgentLines(text: said).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .textSelection(.enabled)
            }
            ForEach(children) { child in
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 5) {
                        StepSymbol(kind: .agent, sign: WorkMark(child.state).sign)
                        Text(verbatim: child.name.isEmpty ? child.id : child.name).lineLimit(1)
                        if !child.model.isEmpty {
                            Text(verbatim: child.model).foregroundStyle(theme.colors.inkFaint)
                        }
                        switch child.state {
                        case .preparing: Text("Getting ready", bundle: .module).foregroundStyle(theme.colors.inkMuted)
                        case .running: Text("Working", bundle: .module).foregroundStyle(theme.colors.inkMuted)
                        default: ChatStepState(state: child.state)
                        }
                    }
                    if !child.text.isEmpty {
                        Text(verbatim: child.text).textSelection(.enabled)
                    }
                }
                .appTextStyle(.footnote)
            }
        }
    }
}

struct CodeTile: View {
    @Environment(\.theme) private var theme
    let text: String
    var output = ""
    var most: CGFloat = 180

    private static let maxTextBytes = 64000
    private static let maxOutputBytes = 128_000

    private enum Chunk: Hashable {
        case command(Int), output(Int)
    }

    private var isLong: Bool {
        TextChunks.exceeds(text, lines: 14, bytes: 2000) || TextChunks.exceeds(output, lines: 14, bytes: 2000)
    }

    var body: some View {
        if isLong {
            let cappedText = TextChunks.cappedHead(text, maxBytes: Self.maxTextBytes)
            let cappedOutput = TextChunks.cappedTail(output, maxBytes: Self.maxOutputBytes)
            let textChunks = TextChunks.split(cappedText.text)
            let outputChunks = TextChunks.split(cappedOutput.text)
            let chunks = textChunks.indices.map(Chunk.command) + outputChunks.indices.map(Chunk.output)
            SteadyScrollView(page: .top) {
                LazyVStack(alignment: .leading, spacing: 2) {
                    ForEach(chunks, id: \.self) { chunk in
                        VStack(alignment: .leading, spacing: 2) {
                            switch chunk {
                            case let .command(index):
                                Text(verbatim: textChunks[index]).foregroundStyle(theme.colors.ink)
                                if cappedText.truncated, index == textChunks.count - 1 {
                                    Text(verbatim: "…").foregroundStyle(theme.colors.inkFaint)
                                }
                            case let .output(index):
                                if index == 0, cappedOutput.truncated {
                                    Text(verbatim: "…").foregroundStyle(theme.colors.inkFaint)
                                }
                                Text(verbatim: outputChunks[index]).foregroundStyle(theme.colors.inkMuted)
                            }
                        }
                        .padding(.top, chunk == .output(0) && !textChunks.isEmpty ? 6 : 0)
                    }
                }
                .appTextStyle(.monoCaption).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading).padding(10)
            }
            .defaultScrollAnchor(output.isEmpty ? .top : .bottom)
            .frame(height: most)
            .well(Radius.md)
        } else {
            SteadyScrollView(upTo: most) {
                VStack(alignment: .leading, spacing: 6) {
                    if !text.isEmpty {
                        Text(verbatim: text).foregroundStyle(theme.colors.ink)
                    }
                    if !output.isEmpty {
                        Text(verbatim: output).foregroundStyle(theme.colors.inkMuted)
                    }
                }
                .appTextStyle(.monoCaption).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading).padding(10)
            }
            .defaultScrollAnchor(output.isEmpty ? .top : .bottom)
            .well(Radius.md)
        }
    }
}

struct ChangeLines: View {
    @Environment(\.theme) private var theme
    let lines: [ChangeLine]
    let most: Int

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(lines.prefix(most).enumerated()), id: \.offset) { _, line in
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(verbatim: line.sign == .added ? "+" : line.sign == .removed ? "−" : " ")
                        .foregroundStyle(line.sign == .added ? theme.colors.ready : line.sign == .removed ? theme.colors.danger : theme.colors.inkFaint)
                    // A line without a letter has no height of its own, and then the row gets a wrong one.
                    Text(verbatim: line.text.isEmpty ? " " : line.text).foregroundStyle(theme.colors.ink)
                }
                .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 5)
                .background(line.sign == .added ? theme.colors.readySoft : line.sign == .removed ? theme.colors.dangerSoft : Color.clear)
            }
            if lines.count > most {
                Text(verbatim: "…").foregroundStyle(theme.colors.inkFaint)
            }
        }
        .appTextStyle(.monoCaption)
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .well(Radius.md)
    }
}
