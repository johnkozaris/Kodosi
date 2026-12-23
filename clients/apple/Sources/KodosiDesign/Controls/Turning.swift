import SwiftUI

public extension View {
    /// Gives a value another one after a while. A change of it begins the while anew.
    func turns<Value: Equatable>(_ value: Binding<Value>, to next: Value, after time: Duration) -> some View {
        task(id: value.wrappedValue) {
            guard value.wrappedValue != next else { return }
            try? await Task.sleep(for: time)
            if !Task.isCancelled { value.wrappedValue = next }
        }
    }
}
