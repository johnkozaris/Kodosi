import Foundation
import KodosiBridge
import SwiftUI

extension EnvironmentValues {
    @Entry var proseFolder: String?
    @Entry var proseShown: [String] = []
    @Entry var measuresProseBlocks = false
    @Entry var messageMenu = false
}

extension View {
    func messageTextSelection() -> some View {
        modifier(MessageTextSelection())
    }
}

public extension View {
    func copiesMessage(
        _ text: String?, beside: Bool = false,
        preview: some Shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous),
    ) -> some View {
        modifier(MessageCopy(text: text, beside: beside, preview: AnyShape(preview)))
    }
}

private struct MessageTextSelection: ViewModifier {
    @Environment(\.messageMenu) private var messageMenu

    func body(content: Content) -> some View {
        if messageMenu {
            content
        } else {
            content.textSelection(.enabled)
        }
    }
}

private struct MessageCopy: ViewModifier {
    @Environment(\.theme) private var theme
    @Environment(\.chatDraft) private var draft
    let text: String?
    let beside: Bool
    let preview: AnyShape
    #if os(macOS)
        @State private var hovered = false
        @State private var quoting: ChatMessageDraft?
        private static let room: CGFloat = 28
    #else
        @State private var selecting = false
    #endif

    func body(content: Content) -> some View {
        #if os(macOS)
            Group {
                if beside, let text {
                    content
                        .padding(.leading, Self.room)
                        .contentShape(Rectangle())
                        .overlay(alignment: .bottomLeading) {
                            CopyKey(text: text, identifier: "chat.message.copy", size: 22)
                                .padding(.bottom, 5)
                                .opacity(hovered ? 1 : 0)
                                .allowsHitTesting(hovered)
                                .accessibilityHidden(true)
                        }
                        .onHover { hovered = $0 }
                        .padding(.leading, -Self.room)
                        .animation(theme.motion.hover, value: hovered)
                        .accessibilityActions { copyAction }
                } else {
                    content.accessibilityActions { copyAction }
                }
            }
            .contextMenu {
                if let text {
                    Button { Pasteboard.copy(text) } label: { Text("Copy", bundle: .module) }
                    if let draft = draft?.messageDraft {
                        Button { quoting = draft } label: { Text("Quote selection", bundle: .module) }
                        Button { draft.write(text) } label: { Text("Add to draft", bundle: .module) }
                    }
                    Divider()
                    if MessageReader.shared.reading == text {
                        Button { MessageReader.shared.stop() } label: { Text("Stop reading", bundle: .module) }
                    } else {
                        Button { MessageReader.shared.read(text) } label: { Text("Read aloud", bundle: .module) }
                    }
                }
            }
            .sheet(item: $quoting) { target in
                SelectableTextSheet(text: text ?? "", quote: target.quote)
                    .onChange(of: draft?.messageDraft?.id, initial: true) { _, current in
                        if current != target.id {
                            quoting = nil
                        }
                    }
            }
        #else
            content
                .environment(\.messageMenu, true)
                .contentShape(.contextMenuPreview, preview)
                .contextMenu {
                    if let text {
                        Button { Pasteboard.copy(text) } label: {
                            Label { Text("Copy", bundle: .module) } icon: { Image(icon: .copy) }
                        }
                        Button { selecting = true } label: {
                            Label { Text("Select text", bundle: .module) } icon: { Image(icon: .focus) }
                        }
                        if let draft = draft?.messageDraft {
                            Button { draft.write(text) } label: { Text("Add to draft", bundle: .module) }
                        }
                        if MessageReader.shared.reading == text {
                            Button { MessageReader.shared.stop() } label: {
                                Label { Text("Stop reading", bundle: .module) } icon: { Image(icon: .stop.fill) }
                            }
                        } else {
                            Button { MessageReader.shared.read(text) } label: {
                                Label { Text("Read aloud", bundle: .module) } icon: { Image(icon: .speaker) }
                            }
                        }
                    }
                }
                .sheet(isPresented: $selecting) {
                    SelectableTextSheet(text: text ?? "", quote: draft?.messageDraft?.quote)
                }
                .accessibilityActions { copyAction }
        #endif
    }

    @ContentBuilder
    private var copyAction: some View {
        if let text {
            Button { Pasteboard.copy(text) } label: { Text("Copy", bundle: .module) }
        }
    }
}

struct CopyKey: View {
    let text: () -> String
    let identifier: String
    let size: CGFloat
    @State private var receipt: String?

    init(text: @escaping @autoclosure () -> String, identifier: String, size: CGFloat = 24) {
        self.text = text
        self.identifier = identifier
        self.size = size
    }

    var body: some View {
        let copied = receipt.map { $0 == text() } ?? false
        IconButton(
            title: copied ? "Copied" : "Copy", bundle: .module, symbol: copied ? .check : .copy,
            identifier: identifier, size: size, active: copied,
        ) {
            let words = text()
            Pasteboard.copy(words)
            receipt = words
        }
        .task(id: receipt) {
            guard receipt != nil else { return }
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled {
                receipt = nil
            }
        }
        .onChange(of: copied) { _, confirmed in
            if !confirmed {
                receipt = nil
            }
        }
    }
}

struct MessageKeys: View {
    @Environment(\.chatDraft) private var draft
    let text: String
    let row: String
    var scope = "chat"
    var insertQuote: ((String) -> Void)?
    @State private var quoting = false
    #if os(iOS)
        private static let size: CGFloat = 30
    #else
        private static let size: CGFloat = 24
    #endif

    var body: some View {
        HStack(spacing: 2) {
            CopyKey(text: text, identifier: "\(scope).message.copy.\(row)", size: Self.size)
            if let quote {
                IconButton(title: "Quote selection", bundle: .module, symbol: .quote, identifier: "\(scope).message.quote.\(row)", size: Self.size) {
                    quoting = true
                }
                .sheet(isPresented: $quoting) { SelectableTextSheet(text: text, quote: quote) }
            }
            let reading = MessageReader.shared.reading == text
            IconButton(
                title: reading ? "Stop reading" : "Read aloud", bundle: .module, symbol: reading ? .stop.fill : .speaker,
                identifier: "\(scope).message.read.\(row)", size: Self.size, active: reading,
            ) {
                if reading {
                    MessageReader.shared.stop()
                } else {
                    MessageReader.shared.read(text)
                }
            }
        }
        .padding(.leading, -Self.size * 0.28)
        .onChange(of: quote == nil) { _, unavailable in
            if unavailable {
                quoting = false
            }
        }
    }

    private var quote: ((String) -> Void)? {
        insertQuote ?? draft?.messageDraft?.quote
    }
}

struct PersonBubble: View {
    @Environment(\.theme) private var theme
    let text: String
    var targets: [ProjectMention] = []
    var pictures: [ChatPicture] = []
    var files: [String] = []
    var copies = false

    var body: some View {
        HStack(spacing: 0) {
            Spacer(minLength: 56)
            let bubble = VStack(alignment: .trailing, spacing: 6) {
                if !pictures.isEmpty {
                    MessagePictures(pictures: pictures).padding(.horizontal, -4)
                }
                if !text.isEmpty {
                    ProjectMessageText(text: text, targets: targets)
                        .appTextStyle(.body).lineSpacing(2).foregroundStyle(theme.colors.ink).messageTextSelection()
                }
                if !files.isEmpty {
                    MessageFiles(files: files)
                }
            }
            .projectBubble()
            if copies, !text.isEmpty {
                bubble.copiesMessage(text, beside: true, preview: ProjectBubble())
            } else {
                bubble
            }
        }
    }
}

/// Keeps the end of a conversation in view while the person reads there. When they scroll up, it leaves their place alone
/// until they come back to the end.
private struct FollowsEnd: ViewModifier {
    @Environment(\.onScreen) private var onScreen
    @Environment(\.scenePhase) private var scenePhase
    @Binding var following: Bool
    @Binding var position: ScrollPosition
    @Binding var holding: Bool
    let atEnd: Binding<Bool>?
    let marker: ScrollViewProxy?
    let onScroll: () -> Void
    @State private var phase = ScrollPhase.idle
    @State private var snapScheduled = false
    @State private var endUpdate = EndUpdate()

    /// Lazy layout can move off the end and back in one pass. Publish only its final position.
    @MainActor
    private final class EndUpdate {
        private var pending: Bool?

        func set(_ value: Bool, on binding: Binding<Bool>) {
            if pending != nil {
                pending = value
                return
            }
            guard value != binding.wrappedValue else { return }
            pending = value
            Task { @MainActor [weak self] in
                guard let self, let pending else { return }
                self.pending = nil
                if binding.wrappedValue != pending { binding.wrappedValue = pending }
            }
        }
    }

    func body(content: Content) -> some View {
        content
            .scrollPosition($position)
            .defaultScrollAnchor(.bottomLeading, for: .initialOffset)
            .defaultScrollAnchor(following && !holding ? .bottomLeading : nil, for: .sizeChanges)
            .onChange(of: onScreen) { _, shown in
                if shown { scheduleSnap() }
            }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active, onScreen { scheduleSnap() }
            }
            .onScrollGeometryChange(for: ScrollGeometry.self) { $0 } action: { old, new in
                let visible = max(0, new.containerSize.height - new.contentInsets.top - new.contentInsets.bottom)
                let end = max(0, new.contentSize.height - visible)
                let offset = new.contentOffset.y + new.contentInsets.top
                let fits = visible > 0 && new.contentSize.height <= visible
                let nearEnd = fits || offset >= end - 40
                if let atEnd { endUpdate.set(nearEnd, on: atEnd) }
                if fits {
                    if !following, !holding { following = true }
                    return
                }
                let sizeChanged = new.contentSize != old.contentSize
                    || new.containerSize != old.containerSize
                    || new.contentInsets != old.contentInsets
                let movedUp = old.contentOffset.y - new.contentOffset.y
                let userScrolling = phase == .tracking || phase == .interacting || phase == .decelerating
                let reading = userScrolling || (!sizeChanged && position.isPositionedByUser)
                if reading, !sizeChanged, abs(movedUp) > Self.leaves(phase) { onScroll() }
                if reading, movedUp > Self.leaves(phase) {
                    if following {
                        following = false
                    }
                } else if sizeChanged || (following && !reading) {
                    if following, !holding, phase == .idle, abs(offset - end) > 0.5 {
                        scheduleSnap()
                    }
                } else if nearEnd, new.contentOffset.y >= old.contentOffset.y,
                          !holding || phase == .interacting || phase == .decelerating
                {
                    if !following {
                        following = true
                    }
                }
            }
            .onScrollPhaseChange { _, new in
                phase = new
                if new == .tracking || new == .interacting { onScroll() }
            }
    }

    private func scheduleSnap() {
        guard !snapScheduled else { return }
        snapScheduled = true
        Task { @MainActor in
            snapScheduled = false
            guard following, !holding, phase == .idle else { return }
            withTransaction(\.disablesAnimations, true) {
                marker?.scrollTo("latest", anchor: .bottom)
                position.scrollTo(edge: .bottom)
            }
        }
    }

    private static func leaves(_ phase: ScrollPhase) -> CGFloat {
        switch phase {
        case .tracking, .interacting, .decelerating:
            0.5
        case .animating, .idle:
            #if os(iOS)
                .infinity
            #else
                8
            #endif
        }
    }
}

public extension View {
    /// `marker` finds the row "latest" behind a lazy list, whose end can lie elsewhere as its height becomes known.
    func followsEnd(
        _ following: Binding<Bool>, position: Binding<ScrollPosition>, holding: Binding<Bool> = .constant(false),
        atEnd: Binding<Bool>? = nil, marker: ScrollViewProxy? = nil, onScroll: @escaping () -> Void = {},
    ) -> some View {
        modifier(FollowsEnd(following: following, position: position, holding: holding, atEnd: atEnd, marker: marker, onScroll: onScroll))
    }
}

public struct LatestKey: View {
    let unread: Int
    let action: () -> Void

    public init(unread: Int = 0, action: @escaping () -> Void) {
        self.unread = unread
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            Label {
                unread > 0 ? Text("\(unread) new", bundle: .module) : Text("Latest", bundle: .module)
            } icon: {
                Image(icon: .arrowDown)
            }
        }
        .buttonStyle(.kodosi(unread > 0 ? .primary : .secondary, size: .small)).padding(8)
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }
}

public struct EarlierKey: View {
    let loading: Bool
    let identifier: String
    let action: () -> Void

    public init(loading: Bool, identifier: String, action: @escaping () -> Void) {
        self.loading = loading
        self.identifier = identifier
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            Label {
                loading ? Text("Loading…", bundle: .module) : Text("Earlier messages", bundle: .module)
            } icon: {
                Image(icon: .arrowUp)
            }
        }
        .buttonStyle(.kodosi(.ghost, size: .small))
        .frame(maxWidth: .infinity)
        .disabled(loading)
        .accessibilityIdentifier(identifier)
    }
}
