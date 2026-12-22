import KodosiBridge
import SwiftUI

enum ProseSpace {
    static let quote: CGFloat = 14
    static let markGap: CGFloat = 6

    static func markSample(_ digits: Int) -> String {
        String(repeating: "0", count: max(digits, 1)) + "."
    }

    static func above(_ block: ProseBlock, after before: ProseBlock?) -> CGFloat {
        guard let before else { return 0 }
        if case let .heading(level, _) = block.body {
            return level < 3 ? 18 : 14
        }
        if case .heading = before.body {
            return 6
        }
        return block.continues(before) ? 5 : 10
    }
}

extension ProseBlock {
    func listIndent(continuing: Bool = false) -> String {
        let levels = continuing || mark == nil ? lists.count : max(0, lists.count - 1)
        return String(repeating: "    ", count: levels)
    }

    var textRuns: [ProseRun]? {
        switch body {
        case let .text(runs), let .heading(_, runs): runs
        case .code, .table, .rule: nil
        }
    }

    var holdsCursor: Bool {
        if case .text = body {
            return true
        }
        return false
    }
}

extension ProseBlock.Mark {
    func label(at level: Int) -> String {
        switch self {
        case .bullet: level.isMultiple(of: 2) ? "•" : "◦"
        case let .number(number): "\(number)."
        case .done: "☑"
        case .todo: "☐"
        }
    }
}

private extension ProseBlock {
    func continues(_ before: ProseBlock) -> Bool {
        guard let list = lists.first, let listBefore = before.lists.first else { return false }
        return (list > 0) == (listBefore > 0)
    }
}

struct ProseRows: View {
    let blocks: [ProseBlock]
    let live: Bool
    let ink: LiveReading?
    #if os(macOS)
        @Environment(\.theme) private var theme
    #endif

    var body: some View {
        #if os(macOS)
            let passages = live ? blocks.indices.map { blocks[$0 ... $0] } : blocks.passages
            ForEach(passages, id: \.startIndex) { passage in
                let index = passage.startIndex
                if !live, blocks[index].textRuns != nil {
                    ProsePassage(blocks: passage, theme: theme)
                        .equatable()
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .modifier(ProseIndent(block: blocks[index], before: before(index)))
                        .accessibilityRepresentation {
                            VStack(alignment: .leading, spacing: 0) {
                                ForEach(passage.indices, id: \.self) { row(at: $0) }
                            }
                        }
                } else {
                    row(at: index)
                }
            }
        #else
            ForEach(blocks.indices, id: \.self) { row(at: $0) }
        #endif
    }

    private func row(at index: Int) -> some View {
        let last = index == blocks.count - 1
        return ProseRow(
            block: blocks[index], before: before(index), live: live && last,
            ink: last && blocks[index].inked ? ink : nil, row: index,
        )
        .equatable()
    }

    private func before(_ index: Int) -> ProseBlock? {
        index > 0 ? blocks[index - 1] : nil
    }
}

private struct ProseIndent: ViewModifier {
    @Environment(\.theme) private var theme
    let block: ProseBlock
    let before: ProseBlock?

    func body(content: Content) -> some View {
        let above = ProseSpace.above(block, after: before)
        content
            .padding(.leading, CGFloat(block.quote) * ProseSpace.quote)
            .padding(.top, above)
            .overlay(alignment: .topLeading) {
                HStack(spacing: ProseSpace.quote - 2) {
                    ForEach(0 ..< block.quote, id: \.self) { level in
                        Capsule().fill(theme.colors.hairline).frame(width: 2)
                            .padding(.top, (before?.quote ?? 0) > level ? 0 : above)
                    }
                }
                .accessibilityHidden(true)
            }
    }
}

private struct ProseRow: View, Equatable {
    @Environment(\.theme) private var theme
    let block: ProseBlock
    let before: ProseBlock?
    let live: Bool
    let ink: LiveReading?
    let row: Int

    nonisolated static func == (lhs: ProseRow, rhs: ProseRow) -> Bool {
        lhs.live == rhs.live && lhs.ink === rhs.ink && lhs.row == rhs.row && lhs.block == rhs.block && lhs.before == rhs.before
    }

    var body: some View {
        HStack(alignment: block.textRuns != nil ? .firstTextBaseline : .top, spacing: 0) {
            ForEach(block.lists.indices, id: \.self) { level in
                ProseMark(
                    mark: level == block.lists.count - 1 ? block.mark : nil, digits: block.lists[level], level: level,
                )
            }
            content.frame(maxWidth: .infinity, alignment: .leading)
        }
        .modifier(ProseIndent(block: block, before: before))
    }

    @ContentBuilder
    private var content: some View {
        let code = theme.colors.ink.opacity(0.08)
        switch block.body {
        case let .text(runs):
            if let ink {
                LiveText(reading: ink, part: .block(row), look: .body(quoted: block.quote > 0), caret: live)
            } else {
                ChatFindText(words: runs.marked(code: code))
                    .appTextStyle(.body).lineSpacing(3)
                    .foregroundStyle(block.quote > 0 ? theme.colors.inkMuted : theme.colors.ink)
                    .messageTextSelection().tint(theme.colors.accentStrong)
                    .cursorAfterLastLine(live)
            }
        case let .heading(level, runs):
            Group {
                if let ink {
                    LiveText(reading: ink, part: .block(row), look: .heading(level))
                } else {
                    ChatFindText(words: runs.marked(code: code))
                        .proseHeading(level).foregroundStyle(theme.colors.ink)
                        .messageTextSelection().tint(theme.colors.accentStrong)
                }
            }
            .accessibilityAddTraits(.isHeader)
        case let .code(language, text):
            ProseCode(language: language, text: text, ink: ink, row: row)
        case let .table(table):
            ProseTableView(table: table)
        case .rule:
            Rectangle().fill(theme.colors.hairline).frame(height: 1).padding(.vertical, 4).accessibilityHidden(true)
        }
    }
}

private extension View {
    @ContentBuilder
    func cursorAfterLastLine(_ shown: Bool) -> some View {
        if shown {
            overlayPreferenceValue(Text.LayoutKey.self) { texts in
                if let text = texts.last, let line = text.layout.last {
                    GeometryReader { proxy in
                        let origin = proxy[text.origin]
                        let end = line.typographicBounds
                        CursorBlock(width: 6, height: 14, blink: .typing)
                            .offset(x: origin.x + end.rect.maxX + 3, y: origin.y + end.origin.y - 14)
                    }
                    .allowsHitTesting(false)
                }
            }
            .transition(.identity)
        } else {
            transition(.identity)
        }
    }

    @ContentBuilder
    func proseHeading(_ level: Int) -> some View {
        switch level {
        case 1: font(mac: 17, ios: .title2, weight: .semibold).tracking(-0.3)
        case 2: font(mac: 15, ios: .title3, weight: .semibold).tracking(-0.2)
        default: font(mac: 13, ios: .headline, weight: .semibold)
        }
    }
}

private struct ProseMark: View {
    @Environment(\.theme) private var theme
    let mark: ProseBlock.Mark?
    let digits: Int
    let level: Int

    var body: some View {
        Text(verbatim: ProseSpace.markSample(digits))
            .appTextStyle(.body).monospacedDigit().hidden()
            .overlay(alignment: .trailing) { sign.fixedSize() }
            .padding(.trailing, ProseSpace.markGap)
    }

    @ContentBuilder
    private var sign: some View {
        if let mark {
            switch mark {
            case .bullet, .number:
                Text(verbatim: mark.label(at: level)).appTextStyle(.body).monospacedDigit()
                    .foregroundStyle(mark == .bullet ? theme.colors.inkFaint : theme.colors.inkMuted)
                    .accessibilityHidden(mark == .bullet)
            case .done:
                taskMark(mark)
                    .foregroundStyle(theme.colors.inkMuted)
                    .accessibilityRepresentation { Text("Completed", bundle: .module) }
            case .todo:
                taskMark(mark)
                    .foregroundStyle(theme.colors.inkFaint)
                    .accessibilityRepresentation { Text("Not completed", bundle: .module) }
            }
        }
    }

    private func taskMark(_ mark: ProseBlock.Mark) -> some View {
        #if os(macOS)
            Text(verbatim: mark.label(at: level)).appTextStyle(.body)
        #else
            Image(icon: mark == .done ? .checked.fill : .checkbox).font(mac: 12, ios: .subheadline, weight: .medium)
        #endif
    }
}
