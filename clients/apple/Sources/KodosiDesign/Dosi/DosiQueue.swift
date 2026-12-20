import KodosiBridge
import SwiftUI

public struct DosiQueue: View {
    @Environment(\.theme) private var theme
    @State private var expanded = false
    let dosi: DosiStore

    public init(_ dosi: DosiStore) {
        self.dosi = dosi
    }

    private var grouped: Bool {
        dosi.queued.count > 1
    }

    private var rowHeight: CGFloat {
        max(26, theme.scaled(26))
    }

    public var body: some View {
        if !dosi.queued.isEmpty {
            VStack(spacing: 0) {
                if grouped {
                    Button { expanded.toggle() } label: {
                        HStack(spacing: 7) {
                            clock
                            Text("\(dosi.queued.count) messages queued", bundle: .module)
                                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                            Spacer(minLength: 0)
                            Image(icon: .disclosure).font(scaled: 8, weight: .bold)
                                .rotationEffect(.degrees(expanded ? 90 : 0)).foregroundStyle(theme.colors.inkFaint)
                        }
                        .padding(.horizontal, 10).frame(minHeight: rowHeight).touchTarget(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityValue(expanded ? Text("Expanded", bundle: .module) : Text("Collapsed", bundle: .module))
                    .accessibilityIdentifier("dosi.queue")
                    .onDisappear { expanded = false }
                }
                if !grouped || expanded {
                    HeightLimit(3 * rowHeight) {
                        SteadyScrollView {
                            VStack(spacing: 0) { rows }
                        }
                        .scrollIndicatorsFlash(onAppear: true)
                        .scrollBounceBehavior(.basedOnSize)
                    }
                    .fixedSize(horizontal: false, vertical: true)
                    .transition(AnyTransition.unfold)
                }
            }
            .background { BezelBackground(shape: RoundedRectangle(cornerRadius: Radius.md), fill: theme.colors.raised, bezel: .quiet) }
            .animation(theme.motion.snappy, value: expanded)
        }
    }

    private var clock: some View {
        Image(icon: .clock).font(scaled: 9, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
    }

    private var rows: some View {
        ForEach(dosi.queued) { queued in
            HStack(spacing: 7) {
                if !grouped { clock }
                VStack(alignment: .leading, spacing: 2) {
                    if !queued.text.isEmpty {
                        Text(verbatim: queued.text).appTextStyle(.footnote).foregroundStyle(theme.colors.ink).lineLimit(1)
                            .help(Text(verbatim: queued.text))
                    }
                    if let files = queued.attachments, !files.isEmpty {
                        MessageFiles(files: files.map(\.name), size: 22)
                    }
                }
                Spacer(minLength: 2)
                IconButton(title: "Do not send", bundle: .module, symbol: .close,
                           identifier: "dosi.queued.remove.\(AccessibilityIdentifier.token(queued.id))", size: 22)
                {
                    dosi.unqueue(queued)
                }
                .accessibilityValue(Text(verbatim: ([queued.text] + (queued.attachments ?? []).map(\.name)).filter { !$0.isEmpty }.formatted()))
            }
            .padding(.leading, grouped ? 26 : 10)
            .padding(.trailing, dosi.queued.count > 3 ? 10 : 3)
            .padding(.vertical, 2).frame(minHeight: rowHeight)
            .transition(AnyTransition.rise)
        }
    }
}

public struct DosiConnectionNote: View {
    @Environment(\.theme) private var theme
    let dosi: DosiStore
    let account: AccountStore
    let connecting: String?

    public init(_ dosi: DosiStore, account: AccountStore, connecting: String?) {
        self.dosi = dosi
        self.account = account
        self.connecting = connecting
    }

    public var body: some View {
        Group {
            if !account.online, dosi.snapshot?.shared == true || connecting != nil {
                HStack(spacing: 8) {
                    Label { Text("Offline", bundle: .module) } icon: { Image(icon: .offline) }
                    Spacer(minLength: 0)
                    Button {
                        account.retryConnection()
                    } label: {
                        Text("Try again", bundle: .module)
                    }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("dosi.retry")
                }
            } else if let problem = dosi.snapshot?.syncProblem {
                HStack(spacing: 8) {
                    Circle().fill(theme.colors.caution).frame(width: 6, height: 6).accessibilityHidden(true)
                    Text(verbatim: problem).fixedSize(horizontal: false, vertical: true)
                }
            } else if let connecting {
                ProgressCaption(text: connecting)
            }
        }
        .padding(.leading, 6)
        .appTextStyle(.footnote)
        .foregroundStyle(theme.colors.inkMuted)
        .accessibilityIdentifier("dosi.connecting")
    }
}
