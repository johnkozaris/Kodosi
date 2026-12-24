import KodosiBridge
import KodosiDesign
import SwiftUI

struct PendingSharesButton: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme

    var body: some View {
        Button { model.resolveShares(review: true) } label: {
            HStack(spacing: 10) {
                Image(icon: .clock).foregroundStyle(theme.colors.accentStrong)
                Text("Pending shares", tableName: "Share").appTextStyle(.subhead)
                Text(model.shares.items.count, format: .number).appTextStyle(.footnote).monospacedDigit()
                    .foregroundStyle(theme.colors.inkMuted)
                Spacer()
                Image(icon: .chevronRight).foregroundStyle(theme.colors.inkMuted)
            }
            .foregroundStyle(theme.colors.ink)
            .padding(.horizontal, 14).padding(.vertical, 8)
            .frame(minHeight: 48)
            .raised(Radius.lg)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScaleStyle())
        .accessibilityIdentifier("share.pending")
        .frame(maxWidth: 760)
        .padding(.horizontal, 16).padding(.vertical, 6)
    }
}

struct PendingShares: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var selected: UUID?
    @State private var discarding = false
    @State private var detent = PresentationDetent.large

    private var current: ShareInbox.Item? {
        model.shares.items.first { $0.id == selected } ?? model.shares.items.last { !$0.reviewed } ?? model.shares.items.last
    }

    var body: some View {
        NavigationStack {
            if let current {
                ShareReview(item: current, detent: $detent)
                    .id(current.id)
                    .onAppear { selected = current.id }
                    .navigationTitle(Text("Pending shares", tableName: "Share"))
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            IconButton(title: "Close", symbol: .close, identifier: "share.close", size: 32) { dismiss() }
                        }
                        if model.shares.items.count > 1 {
                            ToolbarItem(placement: .principal) {
                                Menu {
                                    ForEach(model.shares.items.reversed()) { item in
                                        Button {
                                            selected = item.id
                                            detent = .large
                                        } label: {
                                            let name = item.names.first ?? String(item.text.prefix(64))
                                            Label {
                                                Text(verbatim: item.damaged ? ShareInbox.Failure.unreadable.localizedDescription : name)
                                            } icon: {
                                                if current.id == item.id { Image(icon: .check) }
                                            }
                                            Text(item.date, format: .dateTime.month().day().hour().minute())
                                        }
                                    }
                                } label: {
                                    HStack(spacing: 5) {
                                        Text("Pending shares", tableName: "Share")
                                        Text(model.shares.items.count, format: .number)
                                        Image(icon: .chevrons)
                                    }
                                    .appTextStyle(.subhead)
                                }
                                .accessibilityIdentifier("share.choose")
                            }
                        }
                        ToolbarItem(placement: .topBarTrailing) {
                            Button(role: .destructive) { discarding = true } label: {
                                Image(icon: .trash).frame(width: 44, height: 44)
                            }
                            .accessibilityLabel(Text("Discard", tableName: "Share"))
                            .accessibilityIdentifier("share.discard")
                            .confirmationDialog(Text("Discard this share?", tableName: "Share"), isPresented: $discarding, titleVisibility: .visible) {
                                Button(role: .destructive) {
                                    do { try model.shares.discard(current) } catch { model.commands.report(error) }
                                } label: { Text("Discard", tableName: "Share") }
                            } message: {
                                Text("Only the copy saved in Kodosi will be removed.", tableName: "Share")
                            }
                        }
                    }
            }
        }
        .disabled(model.shares.sending != nil)
        .interactiveDismissDisabled(model.shares.sending != nil)
        .presentationDetents([.medium, .large], selection: $detent)
        .kodosiSheet()
    }
}

private struct ShareReview: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.scenePhase) private var scene
    let item: ShareInbox.Item
    @Binding var detent: PresentationDetent
    @State private var text: String
    @State private var target: ShareTarget?
    @State private var attachments: DraftAttachments?
    @State private var thumbnails: [URL: CGImage] = [:]
    @State private var failure: String?
    @State private var confirming: ShareAction?
    @FocusState private var editing: Bool

    init(item: ShareInbox.Item, detent: Binding<PresentationDetent>) {
        self.item = item
        _detent = detent
        _text = State(initialValue: item.text)
    }

    private var valid: Bool {
        !item.damaged && text.utf8.count <= ShareInbox.maxText && (!item.names.isEmpty || text.contains { !$0.isWhitespace })
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                payload
                if let failure { ErrorNote(message: failure) }
                if let attempted = item.attempted, model.shares.sending == nil {
                    Label {
                        Text("Check \(attempted) before trying again. It may have arrived.", tableName: "Share")
                    } icon: { Image(icon: .warning).foregroundStyle(theme.colors.caution) }
                        .appTextStyle(.footnote)
                        .accessibilityIdentifier("share.uncertain")
                }
                if let attachments {
                    if let target {
                        destination(target, attachments: attachments)
                    } else {
                        choices
                    }
                } else if failure == nil {
                    Spinner(size: 18)
                }
                Text("Saved until \(item.expires.formatted(date: .abbreviated, time: .shortened))", tableName: "Share")
                    .appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
            }
            .frame(maxWidth: 560)
            .padding(16).frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.interactively)
        .scrollBounceBehavior(.basedOnSize)
        .background(theme.colors.surface)
        .task { await prepare() }
        .task(id: text) {
            if text != item.text { try? await Task.sleep(for: .milliseconds(250)) }
            if !Task.isCancelled { save() }
        }
        .onChange(of: scene) { if scene != .active { save() } }
        .onDisappear { save() }
    }

    @ContentBuilder private var payload: some View {
        if let inbox = model.shares.inbox {
            ForEach(inbox.files(of: item), id: \.self) { file in
                ShareLink(item: file) {
                    HStack(spacing: 10) {
                        if let image = thumbnails[file] {
                            Image(decorative: image, scale: 1).resizable().scaledToFill()
                                .frame(width: 52, height: 52)
                                .clipShape(RoundedRectangle(cornerRadius: Radius.sm))
                        } else {
                            FileIcon(name: file.lastPathComponent, kind: .page, size: 28)
                        }
                        Text(verbatim: file.lastPathComponent).appTextStyle(.subhead).lineLimit(2).truncationMode(.middle)
                        Spacer()
                        Image(icon: .share).foregroundStyle(theme.colors.inkMuted)
                    }
                    .frame(minHeight: 44).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text("Share \(file.lastPathComponent)"))
            }
        }
        if !item.damaged {
            TextField(text: $text, axis: .vertical) { Text("Add a message", tableName: "Share") }
                .textFieldStyle(WellTextFieldStyle())
                .lineLimit(1 ... 6)
                .focused($editing)
                .onChange(of: text) { if attachments != nil { failure = nil } }
                .accessibilityIdentifier("share.message")
            if text.utf8.count > ShareInbox.maxText {
                ErrorNote(message: ShareInbox.Failure.longText.localizedDescription)
            }
        }
    }

    private var choices: some View {
        let sessions = model.sessions.entries.filter { $0.canOpen && !$0.isDosi && !$0.hidden && $0.startingChat != true }
        return VStack(alignment: .leading, spacing: 10) {
            Text("Choose a destination", tableName: "Share").appTextStyle(.subhead)
            ForEach(model.dosiComputers) { computer in
                row(.dosi(computer), subtitle: model.dosiAway(computer) ? String(localized: "Offline") : nil, id: computer.device) {
                    Image(icon: .dosi).foregroundStyle(theme.colors.accentStrong)
                }
                .disabled(!model.canChooseDosi(computer))
            }
            ForEach(sessions) { session in
                row(.session(session.audience, name: session.name), subtitle: context(session), id: session.id) {
                    AgentMark(kind: session.agent, account: session.programAccount, size: 26)
                }
                .disabled(session.hostOffline)
            }
            if sessions.isEmpty, model.dosiComputers.isEmpty {
                Text(model.sessions.listed ? "No computer is online" : "Loading sessions")
                    .appTextStyle(.body).foregroundStyle(theme.colors.inkMuted)
            }
        }
    }

    private func context(_ session: RuntimeSession) -> String {
        var parts = [session.hostLabel]
        if session.agent.isAgent { parts.append(session.agent.label) }
        if let folder = session.folderName, folder != session.name { parts.append(folder) }
        if !session.isOwner, let owner = session.ownerName {
            parts.append(String(localized: "Shared by \(owner)"))
        } else if let project = session.projectSharingLabel {
            parts.append(project)
        } else if !session.isOwner || !session.sharedWith.isEmpty {
            parts.append(String(localized: "Shared"))
        }
        if session.hostOffline { parts.append(String(localized: "Offline")) }
        return parts.joined(separator: " · ")
    }

    private func row(_ place: ShareTarget, subtitle: String?, id: String, @ContentBuilder icon: @escaping () -> some View) -> some View {
        Button {
            editing = false
            failure = nil
            target = place
            detent = .medium
            model.chooseShareTarget(place)
        } label: {
            HStack(spacing: 12) {
                icon()
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: place.title).appTextStyle(.body)
                    if let subtitle {
                        Text(verbatim: subtitle).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                Image(icon: .chevronRight).foregroundStyle(theme.colors.inkMuted)
            }
            .foregroundStyle(theme.colors.ink)
            .padding(.horizontal, 14).padding(.vertical, 10)
            .frame(minHeight: 52)
            .raised(Radius.lg)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScaleStyle())
        .accessibilityIdentifier("share.target.\(id)")
    }

    private func destination(_ place: ShareTarget, attachments: DraftAttachments) -> some View {
        let action = model.shareAction(for: place, files: !item.names.isEmpty)
        let paste = if case .paste = action { true } else { false }
        let label = paste ? Text("Paste", tableName: "Share") : Text("Send")
        return VStack(alignment: .leading, spacing: 10) {
            Button {
                target = nil
                detent = .large
                failure = nil
            } label: {
                HStack {
                    VStack(alignment: .leading) {
                        Text(verbatim: place.title).appTextStyle(.headline)
                        if case let .session(chosen, _) = place, let session = model.sessions.session(chosen.id) {
                            Text(verbatim: context(session)).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        }
                    }
                    Spacer()
                    Image(icon: .chevrons)
                }
                .frame(minHeight: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("Change destination", tableName: "Share"))
            .accessibilityValue(Text(verbatim: place.title))
            .accessibilityIdentifier("share.destination")
            if model.shares.sending != nil {
                HStack {
                    Spinner(size: 16)
                    Text("Sending…", tableName: "Share")
                }
            } else if case let .unavailable(reason) = action {
                Text(verbatim: reason).appTextStyle(.callout).foregroundStyle(theme.colors.inkMuted)
                    .accessibilityIdentifier("share.unavailable")
            } else {
                if paste {
                    Text("Paste into the terminal without pressing Return.", tableName: "Share")
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
                Button {
                    if item.attempted == nil { submit(place, action, attachments) } else { confirming = action }
                } label: { label.frame(maxWidth: .infinity) }
                    .buttonStyle(.kodosi(.primary, size: .large))
                    .disabled(!valid)
                    .accessibilityIdentifier(paste ? "share.paste" : "share.send")
                    .confirmationDialog(Text("If it already arrived, this will send a duplicate.", tableName: "Share"),
                                        isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
                                        titleVisibility: .visible, presenting: confirming)
                    { requested in
                        Button { submit(place, requested, attachments) } label: { label }
                    }
            }
        }
    }

    private func prepare() async {
        guard !item.damaged, let inbox = model.shares.inbox else {
            failure = ShareInbox.Failure.unreadable.localizedDescription
            return
        }
        let loaded = DraftAttachments()
        let files = inbox.files(of: item)
        for file in files { loaded.attach(file: { file }, copied: false) }
        await loaded.prepared()
        guard !Task.isCancelled else { return }
        if loaded.refusal == nil, loaded.files.count + loaded.pictures.count == item.names.count {
            let pictures = files.filter { file in !loaded.files.contains { $0.url == file } }
            for (url, picture) in zip(pictures, loaded.pictures) { thumbnails[url] = picture.thumbnail }
            attachments = loaded
        } else {
            failure = ShareInbox.Failure.unreadable.localizedDescription
        }
    }

    @discardableResult private func save() -> ShareInbox.Item? {
        guard valid, model.shares.sending == nil, var saved = model.shares.items.first(where: { $0.id == item.id }) else { return nil }
        guard !saved.reviewed || saved.text != text else { return saved }
        saved.reviewed = true
        saved.text = text
        do {
            try model.shares.save(saved)
            return saved
        } catch {
            failure = ShareInbox.Failure.unreadable.localizedDescription
            return nil
        }
    }

    private func submit(_ place: ShareTarget, _ action: ShareAction, _ attachments: DraftAttachments) {
        guard let saved = save() else { return }
        editing = false
        failure = nil
        Task.immediate {
            do { try await model.sendShare(saved, attachments: attachments, to: place, action: action) }
            catch { failure = error.localizedDescription }
        }
    }
}
