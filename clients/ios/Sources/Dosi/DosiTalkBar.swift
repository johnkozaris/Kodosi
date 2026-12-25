import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiTalkBar: View {
    enum Turn: Equatable {
        case starting
        case listening(words: String)
        case thinking(DosiFace.Mood)
        case speaking(String)
    }

    @Environment(\.theme) private var theme
    let turn: Turn
    let level: Double
    let soniox: Bool
    let end: () -> Void

    var body: some View {
        HStack(spacing: 6) {
            DosiFace(mood: mood, size: 24)
                .frame(width: 34, height: 34)
            HStack(spacing: 8) {
                if listens {
                    TalkLevel(level: level, live: turn != .starting)
                        .transition(.opacity)
                }
                line
                    .appTextStyle(.body)
                    .lineLimit(3)
                    .truncationMode(listens ? .head : .tail)
                    .contentTransition(.opacity)
            }
            .padding(.vertical, 7)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.updatesFrequently)
            .accessibilityIdentifier("dosi.talk.line")
            if soniox {
                Text(verbatim: "Soniox").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            }
            StopKey(size: 34, tint: theme.colors.accent, label: Text("Stop talking"), action: end)
                .tip(Text("Stop talking"))
                .accessibilityIdentifier("dosi.talk.stop")
        }
        .composerField(focused: true)
        .animation(theme.motion.fade, value: mood)
        .animation(theme.motion.fade, value: listens)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("dosi.talk.bar")
    }

    private var listens: Bool {
        switch turn {
        case .starting, .listening: true
        case .thinking, .speaking: false
        }
    }

    private var mood: DosiFace.Mood {
        switch turn {
        case .starting: .resting
        case .listening: .listening
        case let .thinking(mood): mood
        case .speaking: .talking
        }
    }

    private var line: Text {
        switch turn {
        case .starting:
            Text("Getting ready").foregroundStyle(theme.colors.inkMuted)
        case let .listening(words) where words.isEmpty:
            Text(verbatim: DosiFace.Mood.listening.label).foregroundStyle(theme.colors.inkMuted)
        case let .listening(words), let .speaking(words):
            Text(verbatim: words).foregroundStyle(theme.colors.ink)
        case let .thinking(mood):
            Text(verbatim: mood.label).foregroundStyle(theme.colors.inkMuted)
        }
    }
}
