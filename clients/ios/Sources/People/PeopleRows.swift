import KodosiBridge
import KodosiDesign
import SwiftUI
import UIKit

struct PeopleRoute: Hashable {}

struct FriendRoute: Hashable {
    let userId: String
}

struct IncomingRequestRow: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.personActions) private var personActions
    let request: PersonEntry
    let accept: () -> Void

    private var people: PeopleStore {
        model.people
    }

    var body: some View {
        FriendRequestCard(request: request, busy: people.isBusy(request.handle), identifier: "people.request.\(request.handle)") {
            people.decline(request)
        } accept: {
            accept()
        }
        .swipeActions(edge: .leading, allowsFullSwipe: true) {
            Button(action: accept) {
                Label("Accept", icon: .check)
            }
            .tint(theme.colors.accent)
        }
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            Button { people.decline(request) } label: {
                Label("Not now", icon: .close)
            }
            .tint(TileTint.graphite)
            Button { personActions.block(request) } label: {
                Label("Block", icon: .block)
            }
            .tint(theme.colors.danger)
            Button { personActions.report(request) } label: {
                Label("Report", icon: .flag)
            }
            .tint(theme.colors.danger)
        }
        .contextMenu {
            Button(action: accept) {
                Label("Accept", icon: .check)
            }
            Button { people.decline(request) } label: {
                Label("Not now", icon: .close)
            }
            Button(role: .destructive) { personActions.block(request) } label: {
                Label("Block…", icon: .block)
            }
            Button(role: .destructive) { personActions.report(request) } label: {
                Label("Report…", icon: .flag)
            }
        }
    }
}

struct OutgoingRequestRow: View {
    @Environment(AppModel.self) private var model
    let request: PersonEntry

    private var people: PeopleStore {
        model.people
    }

    var body: some View {
        OutgoingRequestCard(request: request, busy: people.isBusy(request.handle), identifier: "people.request.cancel.\(request.handle)") {
            people.cancel(request)
        }
        .swipeActions(edge: .trailing, allowsFullSwipe: true) {
            Button { people.cancel(request) } label: {
                Label("Cancel request", icon: .close)
            }
            .tint(TileTint.graphite)
        }
        .contextMenu {
            Button { people.cancel(request) } label: {
                Label("Cancel request", icon: .close)
            }
            Button { UIPasteboard.general.string = request.handle } label: {
                Label("Copy username", icon: .copy)
            }
        }
    }
}
