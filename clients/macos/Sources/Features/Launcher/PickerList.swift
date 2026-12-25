import KodosiBridge
import KodosiDesign
import SwiftUI

/// A row in the list of a popover. A row that has nothing to pick is a note.
struct PickerRow: Identifiable {
    enum Icon: Equatable {
        case none, folder
        case project(String)
        case account(initial: String, key: String, signedIn: Bool, tint: Color)
        case device(ComputerPower.System?)
        case slot(KodosiIcon)
    }

    let id: String
    let title: String
    var subtitle: String?
    var icon = Icon.none
    var usage: UsageLimit?
    var loadsUsage = false
    var current = false
    /// It does something else than choosing what it names.
    var adds = false
    let pick: (() -> Void)?
}

struct PickerList: View {
    @Environment(\.theme) private var theme
    @Namespace private var pill
    let rows: [PickerRow]
    let identifier: String
    let width: CGFloat
    var subfolders = false
    var initialHighlight: String?
    var close: (() -> Void)?
    @State private var highlighted: String?
    @State private var filter = ""
    @State private var caret: TextSelection?
    @State private var typed = false
    @FocusState private var focus: Focus?

    private enum Focus {
        case list, filter
    }

    private static let visibleRows = 7

    private var rowHeight: CGFloat {
        rows.contains { $0.subtitle != nil } ? 44 : 32
    }

    private var filters: Bool {
        typed || !filter.isEmpty || rows.count > Self.visibleRows
    }

    private var matches: [PickerRow] {
        let query = filter.trimmingCharacters(in: .whitespaces)
        guard !query.isEmpty else { return rows }
        return rows.filter { row in
            row.pick != nil && [row.title, row.subtitle].compactMap(\.self).contains { $0.localizedCaseInsensitiveContains(query) }
        }
    }

    var body: some View {
        let matches = matches
        VStack(alignment: .leading, spacing: 0) {
            if filters {
                filterField.padding(.horizontal, 8).padding(.top, 8)
            }
            ScrollViewReader { proxy in
                ScrollView(.vertical) {
                    VStack(spacing: 2) {
                        ForEach(matches, id: \.id) { row in
                            item(row)
                                .id(row.id)
                        }
                        if matches.isEmpty {
                            Text(rows.isEmpty && subfolders ? String(localized: "No subfolders") : String(localized: "Nothing matches"))
                                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                                .frame(maxWidth: .infinity, minHeight: rowHeight)
                        }
                    }
                    .padding(6)
                }
                .scrollIndicators(matches.count > Self.visibleRows ? .automatic : .never)
                .scrollDisabled(matches.count <= Self.visibleRows)
                .frame(height: CGFloat(min(max(subfolders ? rows.count : matches.count, 1), Self.visibleRows)) * (rowHeight + 2) + 10)
                .onChange(of: highlighted) { _, id in
                    if let id {
                        proxy.scrollTo(id)
                    }
                }
            }
        }
        .frame(width: width)
        .focusable()
        .focused($focus, equals: .list)
        .focusEffectDisabled()
        .onKeyPress(.upArrow) { move(-1) }
        .onKeyPress(.downArrow) { move(1) }
        .onKeyPress(.return) {
            matches.first { $0.id == highlighted }?.pick?()
            return .handled
        }
        .onKeyPress(.escape) {
            guard !filter.isEmpty else { return .ignored }
            caret = nil
            filter = ""
            return .handled
        }
        .takesPopoverEscape(focus != nil && !filter.isEmpty)
        .onKeyPress(phases: .down, action: startFilter)
        .onChange(of: filter) { _, _ in
            highlighted = self.matches.first { $0.pick != nil }?.id
        }
        .onChange(of: focus) { _, focus in
            switch focus {
            case nil:
                close?()
            case .filter:
                Task { caret = TextSelection(insertionPoint: filter.endIndex) }
            case .list:
                break
            }
        }
        .onAppear {
            focus = filters ? .filter : .list
            highlighted = (rows.first { $0.id == initialHighlight } ?? rows.first(where: \.current) ?? rows.first { $0.pick != nil })?.id
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(identifier)
    }

    private var filterField: some View {
        HStack(spacing: 7) {
            Image(icon: .search).font(scaled: 11, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
            TextField("Type to find", text: $filter, selection: $caret)
                .textFieldStyle(.plain)
                .appTextStyle(.footnote)
                .foregroundStyle(theme.colors.ink)
                .tint(theme.colors.accent)
                .focused($focus, equals: .filter)
                .onAppear { focus = .filter }
                .accessibilityIdentifier("\(identifier).filter")
        }
        .padding(.horizontal, 10).frame(height: 28)
        .well(Radius.sm)
    }

    private func startFilter(_ press: KeyPress) -> KeyPress.Result {
        guard focus == .list, press.modifiers.isDisjoint(with: [.command, .control, .option]),
              let character = press.characters.first, !character.isNewline, character.isLetter || character.isNumber
              || character.isPunctuation || character.isSymbol || (character == " " && !filter.isEmpty)
        else { return .ignored }
        filter += press.characters
        if filters {
            focus = .filter
        }
        typed = true
        return .handled
    }

    private func item(_ row: PickerRow) -> some View {
        let lit = row.id == highlighted && row.pick != nil
        return HStack(spacing: 10) {
            if subfolders {
                Image(icon: .folder).font(scaled: 15).foregroundStyle(theme.colors.inkMuted)
            } else {
                PickerIcon(icon: row.icon, usage: row.usage, loadsUsage: row.loadsUsage)
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: row.title)
                    .appTextStyle(.body).fontWeight(.medium)
                    .foregroundStyle(row.pick == nil ? theme.colors.inkFaint : row.adds ? theme.colors.accentStrong : theme.colors.ink)
                if let subtitle = row.subtitle {
                    Text(verbatim: subtitle)
                        .appTextStyle(row.icon == .folder || row.icon == .none ? .monoCaption : .footnote)
                        .foregroundStyle(row.icon == .none ? theme.colors.inkFaint : theme.colors.inkMuted)
                        .truncationMode(row.icon == .folder || row.icon == .none ? .middle : .tail)
                }
            }
            .lineLimit(1)
            Spacer(minLength: 8)
            if let usage = row.usage {
                UsagePercent(limit: usage)
            }
            if subfolders {
                Disclosure()
            } else if row.current {
                Image(icon: .check)
                    .font(scaled: 11, weight: .bold)
                    .foregroundStyle(theme.colors.accentStrong)
                    .transition(AnyTransition.pop)
            }
        }
        .padding(.horizontal, 10)
        .frame(height: rowHeight)
        .background {
            if lit {
                SelectionPill(namespace: pill, radius: Radius.sm)
            }
        }
        .contentShape(Rectangle())
        .onHover { inside in
            if inside, row.pick != nil, highlighted != row.id {
                withAnimation(theme.motion.snappy) { highlighted = row.id }
            }
        }
        .onTapGesture { row.pick?() }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: [row.title, row.subtitle, row.usage?.spoken].compactMap(\.self).joined(separator: ", ")))
        .accessibilityAddTraits(row.pick == nil ? .isStaticText : row.current ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { row.pick?() }
        .accessibilityIdentifier("\(identifier).\(AccessibilityIdentifier.token(row.id))")
    }

    private func move(_ step: Int) -> KeyPress.Result {
        let choices = matches.filter { $0.pick != nil }
        guard !choices.isEmpty else { return .handled }
        let index = choices.firstIndex { $0.id == highlighted } ?? (step > 0 ? -1 : 0)
        highlighted = choices[(index + step + choices.count) % choices.count].id
        return .handled
    }
}

struct PickerIcon: View {
    let icon: PickerRow.Icon
    var usage: UsageLimit?
    let loadsUsage: Bool

    var body: some View {
        switch icon {
        case .none:
            EmptyView()
        case .folder:
            IconTile(symbol: .folder, tint: TileTint.teal, size: 26)
        case let .project(id):
            ProjectSigil(key: id, size: 22)
        case let .account(initial, key, signedIn, tint):
            AccountMark(initial: initial, key: key, signedIn: signedIn, size: 26, usage: usage, loading: loadsUsage, tint: tint)
        case let .device(system):
            IconTile(symbol: .computer(system), tint: TileTint.graphite, size: 26)
        case let .slot(symbol):
            SlotMark(symbol: symbol, round: symbol != .folder)
        }
    }
}

struct AccountMark: View {
    let initial: String
    let key: String
    let signedIn: Bool
    var size: CGFloat = 26
    var usage: UsageLimit?
    var loading = false
    var tint: Color?

    var body: some View {
        let ring = max(1.5, size * 0.075)
        let ringed = usage != nil || loading
        let face = ringed ? size - 2 * (ring + max(1.25, size * 0.06)) : size
        ZStack {
            if signedIn {
                PersonAvatar(name: initial, key: key, size: face, color: tint)
            } else {
                let tint = tint ?? PersonTint.color(for: key)
                AvatarLetters(initial.uppercased(), size: face)
                    .foregroundStyle(tint)
                    .frame(width: face, height: face)
                    .overlay { Circle().strokeBorder(tint, style: StrokeStyle(lineWidth: 1.2, dash: [2.6, 2.2])) }
            }
            if ringed {
                UsageRing(limit: usage, lineWidth: ring, loading: loading)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

struct SlotMark: View {
    @Environment(\.theme) private var theme
    private static let size: CGFloat = 26
    let symbol: KodosiIcon
    let round: Bool

    var body: some View {
        let stroke = StrokeStyle(lineWidth: 1.2, dash: [2.6, 2.2])
        Image(icon: symbol)
            .font(.system(size: Self.size * 0.4, weight: .bold))
            .foregroundStyle(theme.colors.accentStrong)
            .frame(width: Self.size, height: Self.size)
            .overlay {
                if round {
                    Circle().strokeBorder(theme.colors.accent.opacity(0.75), style: stroke)
                } else {
                    RoundedRectangle(cornerRadius: Self.size * 0.3, style: .continuous)
                        .strokeBorder(theme.colors.accent.opacity(0.75), style: stroke)
                }
            }
            .accessibilityHidden(true)
    }
}
