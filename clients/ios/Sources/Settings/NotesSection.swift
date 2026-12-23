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
    @State private var starting: NewSession?
    @State private var startedChat: String?
    let inSheet: Bool

    var body: some View {
        NotesView(
            notes: model.notes,
            targets: NotesTarget.list(
                model.sessions.entries,
                dosiLine: model.dosi.status.takesMessages ? model.dosiComputer?.name : nil,
                dosiWorking: model.dosi.status.state == .working,
                startedChat: startedChat,
            ),
            onSend: send,
            onNewSession: startChat,
            onShare: NotesView.share,
            onOpenUrl: { url in UIApplication.shared.open(url) },
        )
        .sheet(item: $starting) { draft in
            NewSessionSheet(draft: draft) { startedChat = $0 }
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
            starting = NewSession(model, chatOnly: true)
        }
    }

    private func send(to targetId: String, text: String, immediate: Bool, picture: ChatDraftPicture?) async -> Bool {
        guard model.account.isReady, model.notes.raised else { return false }
        if targetId == NotesTarget.dosi {
            guard model.dosi.status.takesMessages, let computer = model.dosiComputer else { return false }
            if immediate {
                return await sends { try await model.dosi.send(text, context: DosiContext(), to: computer) }
            }
            if let picture, !model.dosi.attachments.add(picture) { return false }
            model.dosi.ask(about: text)
            if inSheet {
                model.notes.lower()
            }
            model.asked = .place(.dosi)
            return true
        }
        guard let session = NotesTarget.session(for: targetId, in: model.sessions.entries, startedChat: startedChat),
              session.canControl || !immediate
        else { return false }
        if immediate {
            return await sends { try await model.chats.prompt(text, for: session.agent.rawValue, in: session) }
        }
        let chat = model.chats.chat(session.id)
        if let picture, !chat.attachments.add(picture) { return false }
        chat.write(text)
        if inSheet {
            model.notes.lower()
        }
        model.asked = .place(.session(session.id))
        return true
    }

    private func sends(_ work: () async throws -> Void) async -> Bool {
        do {
            try await work()
            return true
        } catch {
            model.commands.report(error)
            return false
        }
    }
}
