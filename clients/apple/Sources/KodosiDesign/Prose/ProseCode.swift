import SwiftUI

struct ProseCode: View {
    @Environment(\.theme) private var theme
    let language: String
    let text: String
    let ink: LiveReading?
    let row: Int

    private static let maxCodeBytes = 256_000

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Text(verbatim: language).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkFaint).lineLimit(1)
                Spacer(minLength: 0)
                CopyKey(text: ink?.code(at: row) ?? text, identifier: "chat.code.copy", size: 22)
            }
            .padding(.leading, 10).padding(.trailing, 4).controlHeight(28, holdsWords: false)
            Rectangle().fill(theme.colors.hairline.opacity(theme.isDark ? 0.35 : 0.45)).frame(height: 0.5)
                .accessibilityHidden(true)
            if ink == nil, TextChunks.exceeds(text, lines: 40, bytes: 3200) {
                let capped = TextChunks.cappedHead(text, maxBytes: Self.maxCodeBytes)
                let chunks = TextChunks.split(capped.text)
                SteadyScrollView([.horizontal, .vertical]) {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(chunks.indices, id: \.self) { index in
                            Text(verbatim: chunks[index])
                                .appTextStyle(.monoCaption).lineSpacing(2).foregroundStyle(theme.colors.ink)
                                .messageTextSelection()
                                .fixedSize()
                        }
                        if capped.truncated {
                            Text(verbatim: "…").appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkFaint)
                        }
                    }
                    .padding(.horizontal, 10).padding(.vertical, 9)
                }
                .frame(height: 420)
            } else {
                SteadyScrollView(.horizontal) {
                    Group {
                        if let ink {
                            LiveText(reading: ink, part: .block(row), look: .code)
                        } else {
                            Text(verbatim: text).appTextStyle(.monoCaption).lineSpacing(2).foregroundStyle(theme.colors.ink)
                                .messageTextSelection()
                        }
                    }
                    .fixedSize().padding(.horizontal, 10).padding(.vertical, 9)
                }
                .scrollIndicators(.never)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .well(Radius.md)
    }
}
