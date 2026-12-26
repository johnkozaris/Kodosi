import Foundation
import KodosiBridge
import KodosiDesign

/// Where a step of Dosi leads in the app.
public enum DosiLink {
    case session(RuntimeSession)
    case project(ProjectEntry)
    case sessions
    case projects
    case page(URL)
}

public extension AppCore {
    func terminal(named reference: String) -> RuntimeSession? {
        referred(reference, in: sessions.entries, id: \.id, name: \.name)
    }

    func project(named reference: String) -> ProjectEntry? {
        referred(reference, in: projects.entries, id: \.id, name: \.name)
    }

    func link(to target: DosiTarget) -> DosiLink? {
        switch target.kind {
        case .terminal: terminal(named: target.value).map(DosiLink.session)
        case .project: project(named: target.value).map(DosiLink.project)
        case .terminals: .sessions
        case .projects: .projects
        case .url:
            URL(string: target.value).flatMap { ["http", "https"].contains($0.scheme?.lowercased() ?? "") ? .page($0) : nil }
        case .agent, .file, .query, .command, .tool: nil
        }
    }

    /// A window of a computer on the canvas uses the microphone.
    var talkingToWindow: Bool {
        canvas.usingMicrophone
    }

    /// Sends what stands in Dosi's box, or `text` in its place, to the computer and with the context of this moment.
    func sendToDosi(_ text: String? = nil, sent: @escaping () -> Void = {}) {
        let (epoch, context, computer) = (accountEpoch, dosiContext, dosiComputer)
        Task {
            guard accountEpoch == epoch, reachesDosi(on: computer, withFiles: text == nil && !dosi.attachments.isEmpty) else { return }
            do {
                if let text {
                    try await dosi.send(text, context: context, to: computer)
                } else if try await !dosi.submit(context: context, to: computer) {
                    return
                }
                if accountEpoch == epoch { sent() }
            } catch {
                if accountEpoch == epoch { commands.report(error) }
            }
        }
    }
}

/// The one thing that a step of Dosi names by its ID, the end of its ID, or its name.
private func referred<Item>(_ reference: String, in items: [Item], id: KeyPath<Item, String>, name: KeyPath<Item, String>) -> Item? {
    guard !reference.isEmpty else { return nil }
    let named = items.filter { item in
        item[keyPath: id] == reference || (reference.count >= 4 && item[keyPath: id].hasSuffix(reference))
            || item[keyPath: name].caseInsensitiveCompare(reference) == .orderedSame
    }
    let exact = named.filter { $0[keyPath: id] == reference || $0[keyPath: name] == reference }
    return exact.count == 1 ? exact[0] : named.count == 1 ? named[0] : nil
}
