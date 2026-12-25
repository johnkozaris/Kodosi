import KodosiBridge
import SwiftUI

public struct SessionFaceSwitch: View {
    @Binding var face: SessionFace
    let identifier: String

    public init(face: Binding<SessionFace>, identifier: String) {
        _face = face
        self.identifier = identifier
    }

    public var body: some View {
        SegmentedPill(
            selection: $face, options: [SessionFace.terminal, .chat].map { SegmentOption(value: $0, title: $0.label, symbol: $0.symbol) },
            compact: true, symbolic: true, identifier: identifier,
        )
    }
}
