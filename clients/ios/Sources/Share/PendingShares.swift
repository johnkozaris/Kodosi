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
                            ToolbarItem(placement: .principal) { chooser(current) }
                        }
                        ToolbarItem(placement: .topBarTrailing) { discardKey(current) }
                    }
            }
        }
        .disabled(model.shares.sending != nil)
        .interactiveDismissDisabled(model.shares.sending != nil)
        .presentationDetents([.medium, .large], selection: $detent)
        .kodosiSheet()
    }

    private func chooser(_ current: ShareInbox.Item) -> some View {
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

    private func discardKey(_ current: ShareInbox.Item) -> some View {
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
