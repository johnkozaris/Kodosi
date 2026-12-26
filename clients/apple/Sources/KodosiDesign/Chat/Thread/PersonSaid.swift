import KodosiBridge
import SwiftUI

/// All that stands in a message of a person, whoever sent it.
struct PersonSaid: View {
    @Environment(\.theme) private var theme
    let text: String
    var targets: [MentionTarget] = []
    var handoff: ChatMention?
    var pictures: [ChatPicture] = []
    var fromNote: FromNoteLine?
    var files: [String] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let handoff {
                ChatHandOffLine(handoff: handoff)
            }
            if !pictures.isEmpty {
                MessagePictures(pictures: pictures).padding(.horizontal, -4)
            }
            if !text.isEmpty {
                MessageText(text: text, targets: targets)
                    .appTextStyle(.body).lineSpacing(2).foregroundStyle(theme.colors.ink).messageTextSelection()
            }
            fromNote
            if !files.isEmpty {
                MessageFiles(files: files)
            }
        }
    }
}

extension PersonSaid {
    init(_ said: ChatSaid, peers: [ChatPeer], hold: @escaping () -> Void) {
        self.init(text: said.text, targets: said.targets(in: peers), handoff: said.handoff, pictures: said.pictures,
                  fromNote: said.fromNote.map { FromNoteLine(note: $0, hold: hold) }, files: said.files.map(\.name))
    }
}

/// A message of a person in its bubble. Over the words of somebody else stands who sent them.
struct PersonBubble: View {
    @Environment(\.theme) private var theme
    let said: PersonSaid
    var by: ChatPerson?
    var time: Date?
    var copies = false

    var body: some View {
        HStack(spacing: 0) {
            Spacer(minLength: 56)
            VStack(alignment: .trailing, spacing: 5) {
                if let by {
                    sender(by)
                }
                let bubble = said.bubble(ofOthers: by != nil)
                if copies, !said.text.isEmpty {
                    bubble.copiesMessage(said.text, beside: true, preview: BubbleShape())
                } else {
                    bubble
                }
            }
        }
    }

    private func sender(_ person: ChatPerson) -> some View {
        HStack(spacing: 5) {
            Text("Sent by", bundle: .module).appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
            PersonAvatar(name: person.name, key: person.id, size: 15).accessibilityHidden(true)
            Text(verbatim: person.name).appTextStyle(.caption).fontWeight(.semibold)
                .foregroundStyle(theme.colors.inkMuted).lineLimit(1)
            if let time {
                MessageTime(date: time)
            }
        }
    }
}
