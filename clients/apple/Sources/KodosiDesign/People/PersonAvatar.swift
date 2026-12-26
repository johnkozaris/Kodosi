import SwiftUI

public struct PersonAvatar: View {
    static let ringWidth: CGFloat = 2

    @Environment(\.theme) private var theme
    public let name: String
    public var key: String?
    public var size: CGFloat = 28
    public var isSelf = false
    public var ring: Color?
    public var online = false
    public var color: Color?

    public init(
        name: String, key: String? = nil, size: CGFloat = 28, isSelf: Bool = false, ring: Color? = nil, online: Bool = false,
        color: Color? = nil,
    ) {
        self.name = name
        self.key = key
        self.size = size
        self.isSelf = isSelf
        self.ring = ring
        self.online = online
        self.color = color
    }

    static func initials(of name: String) -> String {
        let letters = name.split(separator: " ").prefix(2).compactMap(\.first).map(String.init).joined().uppercased()
        return letters.isEmpty ? "·" : letters
    }

    static func initialsReachRightOfMiddle(of name: String, size: CGFloat) -> CGFloat {
        AvatarLetters.Setting(initials(of: name), in: size).inkWidth / 2
    }

    private var tint: Color {
        color ?? (isSelf ? theme.colors.accent : PersonTint.color(for: key ?? name))
    }

    public var body: some View {
        AvatarLetters(Self.initials(of: name), size: size)
            .foregroundStyle(isSelf ? theme.colors.onAccent : .white)
            .frame(width: size, height: size)
            .background {
                Circle().fill(LinearGradient.lit(tint))
            }
            .overlay {
                if let ring {
                    Circle().stroke(ring, lineWidth: Self.ringWidth).padding(-Self.ringWidth / 2)
                }
            }
            .overlay(alignment: .bottomTrailing) {
                if online {
                    Circle().fill(theme.colors.ready).frame(width: size * 0.3, height: size * 0.3)
                        .overlay { Circle().stroke(ring ?? theme.colors.surface, lineWidth: 1.5) }
                        .offset(x: 1, y: 1)
                }
            }
            .accessibilityLabel(name)
    }
}

public struct AvatarStack: View {
    @Environment(\.theme) private var theme
    @Environment(\.cardFill) private var cardFill
    public struct Person: Identifiable, Sendable {
        public let id: String
        public let name: String
        public var isSelf = false

        public init(id: String, name: String, isSelf: Bool = false) {
            self.id = id
            self.name = name
            self.isSelf = isSelf
        }
    }

    public let people: [Person]
    public var size: CGFloat = 24
    public var limit = 4
    public var ring: Color?

    public init(people: [Person], size: CGFloat = 24, limit: Int = 4, ring: Color? = nil) {
        self.people = people
        self.size = size
        self.limit = limit
        self.ring = ring
    }

    /// One more face takes the room of its number.
    private var shown: ArraySlice<Person> {
        people.prefix(people.count == limit + 1 ? people.count : limit)
    }

    private var more: Int {
        people.count - shown.count
    }

    private var overlap: CGFloat {
        let covered = more > 0 ? shown : shown.dropLast()
        let reach = covered.map { PersonAvatar.initialsReachRightOfMiddle(of: $0.name, size: size) }.max() ?? 0
        return max(0, min(size * 0.28, size / 2 - reach - PersonAvatar.ringWidth))
    }

    public var body: some View {
        let ring = ring ?? cardFill ?? theme.colors.surface
        HStack(spacing: -overlap) {
            ForEach(shown) { person in
                PersonAvatar(name: person.name, key: person.id, size: size, isSelf: person.isSelf, ring: ring)
                    .transition(AnyTransition.pop)
            }
            if more > 0 {
                AvatarLetters("+\(more)", size: size)
                    .foregroundStyle(theme.colors.inkMuted)
                    .frame(width: size, height: size)
                    .background(theme.colors.well, in: Circle())
                    .overlay { Circle().stroke(ring, lineWidth: PersonAvatar.ringWidth).padding(-PersonAvatar.ringWidth / 2) }
            }
        }
        .animation(theme.motion.snappy, value: people.map(\.id))
    }
}
