import KodosiBridge
import SwiftUI

struct WorkingLabel: View {
    @Environment(\.theme) private var theme
    let text: Text

    var body: some View {
        HStack(spacing: 7) {
            Spinner(size: 14)
            text.appTextStyle(.footnote).fontWeight(.semibold).foregroundStyle(theme.colors.accentStrong)
                .lineLimit(1).truncationMode(.middle)
        }
        .accessibilityElement(children: .combine)
    }
}

struct ThinkingDisclosure: View {
    @Environment(\.theme) private var theme
    let text: String
    let live: Bool
    var writing: ChatWriting?
    var seconds: Int?
    var reveal = false
    var hold: (() -> Void)?
    var onToggle: ((Bool) -> Void)?
    @State private var userOpen: Bool?

    private var shown: Bool {
        userOpen ?? live
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            Button {
                hold?()
                let expanded = !shown
                userOpen = expanded
                onToggle?(expanded)
            } label: {
                HStack(spacing: 6) {
                    Image(icon: .disclosure).font(mac: 8, ios: .caption2, weight: .bold)
                        .rotationEffect(.degrees(shown ? 90 : 0))
                    if live {
                        WorkingLabel(text: Text("Thinking", bundle: .module))
                    } else if let seconds {
                        Text("Thought for \(seconds)s", bundle: .module)
                    } else {
                        Text("Thought", bundle: .module)
                    }
                }
                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                .controlHeight(24).touchTarget(Rectangle())
            }
            .buttonStyle(.plain).disabled(text.isEmpty)
            .accessibilityValue(shown ? Text("Expanded", bundle: .module) : Text("Collapsed", bundle: .module))
            if shown, !text.isEmpty {
                ReasoningBox(text: text, live: live, writing: writing)
                    .transition(.opacity)
            }
        }
        .onChange(of: reveal, initial: true) { _, show in
            if show { userOpen = true }
        }
    }
}

struct ReasoningBox: View {
    @Environment(\.theme) private var theme
    private let text: String
    private let live: Bool
    private let writing: ChatWriting?
    private let grouped: Bool

    init(texts: [String]) {
        text = texts.joined(separator: "\n\n")
        live = false
        writing = nil
        grouped = true
    }

    fileprivate init(text: String, live: Bool, writing: ChatWriting?) {
        self.text = text
        self.live = live
        self.writing = writing
        grouped = false
    }

    var body: some View {
        let long = writing == nil && TextChunks.exceeds(text, lines: 12, bytes: 2000)
        SteadyScrollView {
            Group {
                if let writing {
                    LiveLines(writing: writing)
                } else if long {
                    let capped = TextChunks.cappedHead(text, maxBytes: 128_000)
                    let chunks = TextChunks.split(capped.text)
                    LazyVStack(alignment: .leading, spacing: 2) {
                        ForEach(chunks.indices, id: \.self) { index in
                            Text(verbatim: chunks[index])
                        }
                        if capped.truncated {
                            Text(verbatim: "…").foregroundStyle(theme.colors.inkFaint)
                        }
                    }
                } else if grouped {
                    Text(verbatim: text)
                } else {
                    AgentLines(text: text)
                }
            }
            .font(mac: 12, ios: .footnote).lineSpacing(2).foregroundStyle(theme.colors.inkMuted)
            .textSelection(.enabled).transition(.identity)
            .frame(maxWidth: .infinity, alignment: .leading).padding(10)
        }
        .defaultScrollAnchor(live ? .bottom : .top)
        .frame(minHeight: long ? 160 : nil, maxHeight: 160).fixedSize(horizontal: false, vertical: !long)
        .well(Radius.sm)
    }
}
