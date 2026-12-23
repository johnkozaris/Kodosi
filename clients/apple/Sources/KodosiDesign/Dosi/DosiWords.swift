import KodosiBridge

extension DosiTool {
    var symbol: KodosiIcon {
        switch target?.kind {
        case .url: .web
        case .file: .doc
        case .query: .search
        case .command: .prompt
        default: action.symbol
        }
    }
}

extension DosiTool.Action {
    var symbol: KodosiIcon {
        switch self {
        case .look: .eye
        case .read: .doc
        case .type: .keyboard
        case .press: .command
        case .start: .play
        case .interrupt: .stop.fill
        case .close: .close
        case .show: .windows
        case .wait: .clock
        case .post: .chats
        case .run: .prompt
        case .write: .compose
        case .edit: .edit
        case .search: .search
        case .fetch: .web
        case .plan: .tasks
        case .delegate: .agents
        case .other: .tools
        }
    }
}

extension ChatToolKind {
    var symbol: KodosiIcon {
        switch self {
        case .command: .prompt
        case .read: .doc
        case .edit: .edit
        case .write: .compose
        case .search: .search
        case .web: .web
        case .agent: .agents
        case .skill, .other: .tools
        case .question: .ask
        case .plan: .tasks
        }
    }
}
