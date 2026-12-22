import KodosiBridge
import KodosiDesign
import SwiftUI
import UIKit

struct NotesPlace: View {
    @Environment(AppModel.self) private var model

    private var notes: MyNotes {
        model.notes
    }

    var body: some View {
        ZStack {
            NotesGround().ignoresSafeArea()
            if notes.raised {
                NotesHostView(inSheet: false)
            }
        }
        .onAppear { notes.raise() }
        .onDisappear {
            UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
            notes.lower()
        }
    }
}

struct NotesKey: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if model.notes.notebook != nil {
            Button { model.notes.raise() } label: {
                Label("Notes", icon: .notes)
            }
            .buttonStyle(.kodosi(.ghost, size: .small))
            .accessibilityIdentifier("launch.notes")
        }
    }
}

struct NotesHostView: View {
    @Environment(AppModel.self) private var model
    @State private var starting: NewSessionRequest?
    @State private var startedChat: String?
    let inSheet: Bool

    var body: some View {
        NotesView(
            notes: model.notes,
            targets: NotesTarget.list(
                model.sessions.entries,
                dosiLine: model.dosiConnected ? model.dosiComputer?.name : nil,
                dosiWorking: model.dosi.state == .working,
                startedChat: startedChat,
            ),
            onSend: send,
            onNewSession: startChat,
            onShare: NotesView.share,
            onOpenUrl: { url in UIApplication.shared.open(url) },
        )
        .sheet(item: $starting) { request in
            NewSessionSheet(request: request, online: model.account.computers.map(\.deviceId)) { id in
                if starting?.id == request.id { startedChat = id }
            }
        }
        .onChange(of: model.account.userId) {
            starting = nil
            startedChat = nil
        }
    }

    private var startChat: (@MainActor () -> Void)? {
        guard model.account.isReady else { return nil }
        return {
            guard model.account.isReady, model.notes.raised, starting == nil else { return }
            starting = NewSessionRequest(chatOnly: true)
        }
    }

    private func send(to targetId: String, text: String, immediate: Bool, picture: ChatDraftPicture?) async -> Bool {
        guard model.account.isReady, model.notes.raised else { return false }
        if targetId == NotesTarget.dosi {
            guard model.dosiConnected, let computer = model.dosiComputer else { return false }
            if immediate {
                do {
                    try await model.dosi.send(text, context: DosiContext(), to: computer)
                    return true
                } catch {
                    model.commands.report(error)
                    return false
                }
            }
            if let picture, !model.dosi.attachments.add(picture) { return false }
            model.dosi.ask(about: text)
            if inSheet {
                model.notes.lower()
            }
            model.shareRoute = .dosi
            return true
        }
        guard let session = NotesTarget.session(for: targetId, in: model.sessions.entries, startedChat: startedChat),
              session.canControl || !immediate
        else { return false }
        let chat = model.sessions.chats.chat(session.id)
        if immediate {
            return await chat.sendStandalone(text, promptFor: (session.agent.rawValue, session.incarnationId))
        }
        if let picture, !chat.attachments.add(picture) { return false }
        chat.write(text)
        if inSheet {
            model.notes.lower()
        }
        model.shareRoute = .session(session.id)
        return true
    }
}
