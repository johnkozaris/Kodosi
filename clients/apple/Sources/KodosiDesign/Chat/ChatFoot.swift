import KodosiBridge
import SwiftUI

struct ChatNowLine: View {
    let chat: SessionChat

    var body: some View {
        WorkingLabel(text: Text(verbatim: ChatWords.now(chat.now, in: chat)))
            .frame(maxWidth: .infinity, alignment: .leading)
            .controlHeight(20)
            .accessibilityIdentifier("chat.live")
    }
}

struct ChatTurnFoot: View {
    @Environment(\.theme) private var theme
    let end: ChatEnd
    let row: String
    var words: String?
    var showKeys = true

    var body: some View {
        HStack(spacing: 8) {
            switch end.how {
            case .stopped: tag(Text("Stopped", bundle: .module))
            case .failed: tag(Text("Failed", bundle: .module))
            case .refused: tag(Text("Refused", bundle: .module))
            case .done: EmptyView()
            }
            if let words {
                MessageKeys(text: words, row: row)
                    .opacity(showKeys ? 1 : 0)
                    .allowsHitTesting(showKeys)
            }
            if end.ms > 0 {
                Text("worked for \(ChatWords.duration(end.ms))", bundle: .module)
                    .appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
            }
        }
        .transition(.opacity)
    }

    private func tag(_ text: Text) -> some View {
        text.appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
            .padding(.horizontal, 9).controlHeight(20)
            .raisedCapsule(fill: theme.colors.raised)
    }
}

struct ChatNoteView: View {
    @Environment(\.theme) private var theme
    let note: ChatNote

    var body: some View {
        switch note {
        case .reverted:
            Text("Chat rewound. File changes remain.", bundle: .module)
                .appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
        case .compacted:
            Text("compacted", bundle: .module)
                .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                .padding(.horizontal, 10).controlHeight(22)
                .raisedCapsule(fill: theme.colors.raised)
                .frame(maxWidth: .infinity)
        case .signedOut:
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                StatusSign(form: .key, size: 12)
                VStack(alignment: .leading, spacing: 4) {
                    Text("Needs you to sign in", bundle: .module).appTextStyle(.footnote).fontWeight(.semibold)
                        .foregroundStyle(theme.colors.ink)
                    Text("Sign in with its own steps in the terminal.", bundle: .module).appTextStyle(.footnote)
                        .foregroundStyle(theme.colors.inkMuted)
                }
            }
        case let .recap(text):
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Image(icon: .textAppend).font(mac: 11, ios: .footnote, weight: .semibold)
                    .foregroundStyle(theme.colors.inkFaint)
                VStack(alignment: .leading, spacing: 3) {
                    Text("Recap", bundle: .module).appTextStyle(.footnote).fontWeight(.semibold)
                        .foregroundStyle(theme.colors.inkMuted)
                    Text(verbatim: text).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .textSelection(.enabled)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
        case let .failed(error, text):
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                StatusSign(form: .failed, size: 12)
                VStack(alignment: .leading, spacing: 4) {
                    Text(verbatim: error).appTextStyle(.footnote).fontWeight(.semibold).foregroundStyle(theme.colors.ink)
                        .textSelection(.enabled)
                    if !text.isEmpty {
                        Text(text).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).textSelection(.enabled)
                    }
                }
            }
        }
    }
}

extension View {
    func chatColumn() -> some View {
        frame(maxWidth: 760).frame(maxWidth: .infinity)
    }
}
