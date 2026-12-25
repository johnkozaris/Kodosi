import Foundation
import KodosiBridge
import SwiftUI

extension EnvironmentValues {
    @Entry var proseFolder: String?
    @Entry var proseShown: [String] = []
    @Entry var measuresProseBlocks = false
    @Entry var messageMenu = false
    @Entry var messageBox: any MessageBox?
}

/// The message box beside a conversation, which also takes words from its messages.
@MainActor
protocol MessageBox: AnyObject {
    /// The conversation that the box writes to, while it takes words.
    var conversation: String? { get }
    func add(_ words: String)
    func cite(_ words: String)
}

extension MessageBox {
    var messageDraft: MessageDraft? {
        conversation.map { MessageDraft(box: self, id: $0) }
    }
}

/// The box of one conversation. Words that a person chose there never reach another one that opened meanwhile.
@MainActor
struct MessageDraft: Identifiable {
    fileprivate let box: any MessageBox
    let id: String

    func write(_ words: String) {
        if box.conversation == id { box.add(words) }
    }

    func quote(_ words: String) {
        if !words.isEmpty, box.conversation == id { box.cite(words) }
    }
}

extension SessionChat: MessageBox {
    var conversation: String? { canWriteMessage ? destination : nil }

    func add(_ words: String) {
        write(words)
    }

    func cite(_ words: String) {
        quote = words
        drafted += 1
    }
}

extension DosiStore: MessageBox {
    var conversation: String? { snapshot?.conversation?.id ?? "" }

    func add(_ words: String) {
        ask(about: words)
    }

    func cite(_ words: String) {
        ask(about: words.quoted + "\n\n")
    }
}

/// The words of a message that a person looks at to copy or quote some of them.
private struct MessageSelection: Identifiable {
    let id = UUID()
    let draft: MessageDraft?
}

private struct SelectsWords: ViewModifier {
    @Environment(\.messageBox) private var box
    let text: String
    @Binding var selection: MessageSelection?

    func body(content: Content) -> some View {
        content.sheet(item: $selection) { selection in
            let draft = selection.draft?.id == box?.conversation ? selection.draft : nil
            SelectableTextSheet(text: text, quote: draft?.quote)
        }
    }
}

extension View {
    func messageTextSelection() -> some View {
        modifier(MessageTextSelection())
    }
}

public extension View {
    /// What a person can do with the text of a message. `find` looks for words in the whole conversation.
    func copiesMessage(
        _ text: String?, beside: Bool = false, find: (() -> Void)? = nil,
        preview: some Shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous),
    ) -> some View {
        modifier(MessageCopy(text: text, beside: beside, find: find, preview: AnyShape(preview)))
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
    @Environment(\.messageBox) private var box
    let text: String?
    let beside: Bool
    let find: (() -> Void)?
    let preview: AnyShape
    @State private var selection: MessageSelection?
    #if os(macOS)
        @State private var hovered = false
        private static let room: CGFloat = 28
    #endif

    func body(content: Content) -> some View {
        face(content)
            .contextMenu {
                if let text { menu(text) }
            }
            .modifier(SelectsWords(text: text ?? "", selection: $selection))
            .accessibilityActions {
                if let text { key("Copy", .copy) { Pasteboard.copy(text) } }
            }
    }

    @ContentBuilder private func face(_ content: Content) -> some View {
        #if os(macOS)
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
            } else {
                content
            }
        #else
            content.environment(\.messageMenu, true).contentShape(.contextMenuPreview, preview)
        #endif
    }

    @ContentBuilder private func menu(_ text: String) -> some View {
        let draft = box?.messageDraft
        key("Copy", .copy) { Pasteboard.copy(text) }
        #if os(macOS)
            if draft != nil {
                key("Quote selection", .quote) { selection = MessageSelection(draft: draft) }
            }
        #else
            key("Select text", .focus) { selection = MessageSelection(draft: draft) }
        #endif
        if let draft {
            key("Add to draft", .textAppend) { draft.write(text) }
        }
        Divider()
        if MessageReader.shared.reading == text {
            key("Stop reading", .stop.fill) { MessageReader.shared.stop() }
        } else {
            key("Read aloud", .speaker) { MessageReader.shared.read(text) }
        }
        if let find {
            Divider()
            key("Find in chat", .search, action: find)
        }
    }

    private func key(_ title: LocalizedStringKey, _ icon: KodosiIcon, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            #if os(macOS)
                Text(title, bundle: .module)
            #else
                Label { Text(title, bundle: .module) } icon: { Image(icon: icon) }
            #endif
        }
    }
}

/// Copies and says so for a moment.
public struct CopyKey: View {
    private let text: () -> String
    private let title: LocalizedStringKey
    private let bundle: Bundle?
    private let identifier: String
    private let size: CGFloat
    @State private var receipt: String?

    public init(text: @escaping @autoclosure () -> String, title: LocalizedStringKey, identifier: String, size: CGFloat = 24) {
        self.init(text: text, title: title, bundle: nil, identifier: identifier, size: size)
    }

    init(text: @escaping @autoclosure () -> String, identifier: String, size: CGFloat = 24) {
        self.init(text: text, title: "Copy", bundle: .module, identifier: identifier, size: size)
    }

    private init(text: @escaping () -> String, title: LocalizedStringKey, bundle: Bundle?, identifier: String, size: CGFloat) {
        self.text = text
        self.title = title
        self.bundle = bundle
        self.identifier = identifier
        self.size = size
    }

    public var body: some View {
        let copied = receipt.map { $0 == text() } ?? false
        IconButton(
            title: copied ? "Copied" : title, bundle: copied ? .module : bundle, symbol: copied ? .check : .copy,
            identifier: identifier, size: size, active: copied,
        ) {
            let words = text()
            Pasteboard.copy(words)
            receipt = words
        }
        .turns($receipt, to: nil, after: .seconds(2))
        .onChange(of: copied) { _, confirmed in
            if !confirmed {
                receipt = nil
            }
        }
        #if os(iOS)
        .sensoryFeedback(.success, trigger: copied) { _, copied in copied }
        #endif
    }
}

struct MessageKeys: View {
    @Environment(\.messageBox) private var box
    let text: String
    let row: String
    var scope = "chat"
    @State private var selection: MessageSelection?
    #if os(iOS)
        private static let size: CGFloat = 30
    #else
        private static let size: CGFloat = 24
    #endif

    var body: some View {
        HStack(spacing: 2) {
            CopyKey(text: text, identifier: "\(scope).message.copy.\(row)", size: Self.size)
            if let draft = box?.messageDraft {
                IconButton(title: "Quote selection", bundle: .module, symbol: .quote, identifier: "\(scope).message.quote.\(row)", size: Self.size) {
                    selection = MessageSelection(draft: draft)
                }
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
        .modifier(SelectsWords(text: text, selection: $selection))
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
            // SwiftUI holds on to the first offset, the end, until something scrolls. What a person opens there would jump away.
            .onAppear(perform: scheduleSnap)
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

private extension String {
    /// The words as a quote in a message.
    var quoted: String {
        components(separatedBy: .newlines).map { "> " + $0 }.joined(separator: "\n")
    }
}
