import KodosiBridge
import KodosiDesign
import SwiftUI

struct RenameSheet: View {
    @Environment(\.dismiss) private var dismiss
    @State private var name: String
    @FocusState private var focused: Bool
    let title: LocalizedStringKey
    let field: LocalizedStringKey
    let identifier: String
    let rename: (String) -> Void

    init(title: LocalizedStringKey, field: LocalizedStringKey, name: String, identifier: String, rename: @escaping (String) -> Void) {
        _name = State(initialValue: name)
        self.title = title
        self.field = field
        self.identifier = identifier
        self.rename = rename
    }

    /// Something is typed. Whether it can be a name, the engine says.
    private var valid: Bool {
        !name.allSatisfy(\.isWhitespace)
    }

    var body: some View {
        TextField(field, text: $name)
            .focused($focused)
            .submitLabel(.done)
            .onSubmit(save)
            .accessibilityIdentifier("\(identifier).field")
            .padding(.horizontal, 20)
            .padding(.top, 4)
            .frame(maxWidth: 560, maxHeight: .infinity, alignment: .top)
            .frame(maxWidth: .infinity)
            .sheetPage(Text(title), detents: [.height(132)], leave: .cancel("\(identifier).cancel")) {
                Button("Rename", action: save).disabled(!valid).accessibilityIdentifier("\(identifier).save")
            }
            .onAppear { focused = true }
    }

    private func save() {
        guard valid else { return }
        rename(name)
        dismiss()
    }
}
