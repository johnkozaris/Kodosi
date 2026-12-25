import SwiftUI

/// What a person opened in the rows of a page. The page lets go of a row that is far from what is in sight, and makes it anew.
/// It lives as long as the page, and holds only what somebody touched there.
@MainActor
final class RowStates {
    fileprivate var kept: [String: Any] = [:]
}

extension EnvironmentValues {
    /// Without it a row keeps its state only as long as it exists.
    @Entry var rowStates: RowStates?
    /// The row or step that a state belongs to.
    @Entry var rowName = ""
}

/// The state of a row that comes back with the row.
@propertyWrapper
@MainActor
struct RowState<Value>: DynamicProperty {
    @Environment(\.rowStates) private var states
    @Environment(\.rowName) private var row
    @State private var value: Value?
    private let name: String
    private let first: Value

    init(wrappedValue: Value, _ name: String) {
        first = wrappedValue
        self.name = name
    }

    var wrappedValue: Value {
        get { value ?? states?.kept["\(row).\(name)"] as? Value ?? first }
        nonmutating set {
            value = newValue
            states?.kept["\(row).\(name)"] = newValue
        }
    }

    var projectedValue: Binding<Value> {
        Binding { wrappedValue } set: { wrappedValue = $0 }
    }
}
