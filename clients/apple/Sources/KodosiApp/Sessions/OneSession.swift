import KodosiBridge
import KodosiDesign
import SwiftUI

/// Shows one session of the list. It draws again when that session changes, so the list around it does not have to.
public struct OneSession<Content: View>: View {
    @Environment(AppCore.self) private var app
    private let id: String
    private let content: (RuntimeSession) -> Content

    public init(_ id: String, @ContentBuilder _ content: @escaping (RuntimeSession) -> Content) {
        self.id = id
        self.content = content
    }

    public var body: some View {
        if let session = app.sessions.session(id) {
            content(session)
        }
    }
}
