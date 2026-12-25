import KodosiBridge
import KodosiDesign
import SwiftUI

/// Takes a new name for a session in place of the old one. Leaving the field gives it up.
struct SessionNameField: View {
    @Environment(SessionStore.self) private var sessions
    let session: RuntimeSession
    @Binding var renaming: Bool
    /// Runs after Return and Escape.
    var done: () -> Void = {}
    @State private var draft = ""
    @FocusState private var focused: Bool

    var body: some View {
        TextField("Name", text: $draft)
            .textFieldStyle(.plain)
            .startsFocused($focused)
            .onAppear { draft = session.name }
            .onSubmit {
                sessions.rename(session, to: draft)
                renaming = false
                done()
            }
            .onExitCommand {
                renaming = false
                done()
            }
            .onChange(of: focused) { _, focused in
                if !focused { renaming = false }
            }
    }
}
