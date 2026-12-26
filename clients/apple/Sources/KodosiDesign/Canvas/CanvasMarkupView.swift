import KodosiBridge
import SwiftUI

private enum MarkupPen: CaseIterable {
    case red, blue, ink, highlight

    var color: Color {
        switch self {
        case .red: Color(red: 0.88, green: 0.24, blue: 0.24)
        case .blue: Color(red: 0.15, green: 0.39, blue: 0.92)
        case .ink: Color(red: 0.09, green: 0.09, blue: 0.11)
        case .highlight: Color(red: 0.98, green: 0.80, blue: 0.08)
        }
    }

    var opacity: Double {
        self == .highlight ? 0.42 : 1
    }

    /// A part of the picture's diagonal, so that a stroke looks alike on every size of it.
    var width: CGFloat {
        self == .highlight ? 0.028 : 0.0065
    }

    var title: String {
        switch self {
        case .red: String(localized: "Red", bundle: .module)
        case .blue: String(localized: "Blue", bundle: .module)
        case .ink: String(localized: "Ink", bundle: .module)
        case .highlight: String(localized: "Highlight", bundle: .module)
        }
    }
}

private struct MarkupStroke {
    let pen: MarkupPen
    /// Places on the picture, from 0 to 1 in both directions.
    var points: [CGPoint]

    func path(in size: CGSize) -> Path {
        let points = points.map { CGPoint(x: $0.x * size.width, y: $0.y * size.height) }
        return Path { path in
            guard let first = points.first, let last = points.last else { return }
            path.move(to: first)
            for (from, to) in zip(points, points.dropFirst()) {
                path.addQuadCurve(to: CGPoint(x: (from.x + to.x) / 2, y: (from.y + to.y) / 2), control: from)
            }
            // A tap leaves a dot, which needs a line of some length.
            path.addLine(to: points.count > 1 ? last : CGPoint(x: last.x + 0.5, y: last.y))
        }
    }
}

/// The picture with what a person drew on it, on the screen and in the file for the agent.
private struct MarkedPicture: View {
    let picture: CGImage
    let strokes: [MarkupStroke]

    var body: some View {
        Image(decorative: picture, scale: 1)
            .resizable()
            .overlay {
                Canvas { context, size in
                    for stroke in strokes {
                        let width = max(2, hypot(size.width, size.height) * stroke.pen.width)
                        context.stroke(stroke.path(in: size), with: .color(stroke.pen.color.opacity(stroke.pen.opacity)),
                                       style: StrokeStyle(lineWidth: width, lineCap: .round, lineJoin: .round))
                    }
                }
            }
            .aspectRatio(CGFloat(picture.width) / CGFloat(picture.height), contentMode: .fit)
    }
}

/// A picture of what the canvas showed. A person draws on it without touching the thing itself, and sends it with a note.
public struct CanvasMarkupView: View {
    @Environment(\.theme) private var theme
    private let picture: CGImage
    private let title: String
    private let sending: Bool
    private let cancel: () -> Void
    private let send: (CGImage, String) -> Void
    @State private var strokes: [MarkupStroke] = []
    /// Where the stroke began that a finger still draws.
    @State private var began: CGPoint?
    @State private var pen = MarkupPen.red
    @State private var note = ""
    @FocusState private var writing: Bool

    public init(picture: CGImage, title: String, sending: Bool, cancel: @escaping () -> Void, send: @escaping (CGImage, String) -> Void) {
        self.picture = picture
        self.title = title
        self.sending = sending
        self.cancel = cancel
        self.send = send
    }

    private var empty: Bool {
        strokes.isEmpty && note.allSatisfy(\.isWhitespace)
    }

    public var body: some View {
        VStack(spacing: 0) {
            tools
            Hairline()
            MarkedPicture(picture: picture, strokes: strokes)
                .overlay { GeometryReader { area in Color.clear.contentShape(Rectangle()).gesture(draw(on: area.size)) } }
                .accessibilityLabel(title)
                .padding(8)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(theme.colors.well)
            Hairline()
            words
        }
        .disabled(sending)
        .background(theme.colors.sheet)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("canvas.markup.view")
    }

    private var tools: some View {
        HStack(spacing: 8) {
            Button(action: cancel) { Text("Cancel", bundle: .module) }
                .buttonStyle(.kodosi(.ghost, size: .small))
                // Escape leaves a drawing alone. Only the key throws it away.
                .keyboardShortcut(empty ? .cancelAction : nil)
                .accessibilityIdentifier("canvas.markup.cancel")
            Text(title)
                .appTextStyle(.footnote).fontWeight(.semibold).foregroundStyle(theme.colors.inkMuted)
                .lineLimit(1).truncationMode(.middle)
                .frame(maxWidth: .infinity, alignment: .leading)
            ForEach(MarkupPen.allCases, id: \.self) { choice in
                Button { pen = choice } label: {
                    Circle().fill(choice.color).frame(width: 18, height: 18)
                        .overlay { Circle().strokeBorder(theme.colors.inkFaint.opacity(0.5), lineWidth: 1) }
                        .padding(3)
                        .overlay { if pen == choice { Circle().strokeBorder(theme.colors.ink, lineWidth: 2) } }
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .help(choice.title)
                .accessibilityLabel(choice.title)
                .accessibilityAddTraits(pen == choice ? .isSelected : [])
            }
            IconButton(title: "Undo", bundle: .module, symbol: .undo, identifier: "canvas.markup.undo") { strokes.removeLast() }
                .disabled(strokes.isEmpty)
            IconButton(title: "Clear", bundle: .module, symbol: .trash, identifier: "canvas.markup.clear") { strokes.removeAll() }
                .disabled(strokes.isEmpty)
        }
        .padding(.horizontal, 10).padding(.vertical, 6)
    }

    private var words: some View {
        HStack(spacing: 8) {
            TextField(String(localized: "Add a note about your markup…", bundle: .module), text: $note)
                .textFieldStyle(.plain).appTextStyle(.body)
                .padding(.horizontal, 12).padding(.vertical, 8)
                .background(theme.colors.well, in: RoundedRectangle(cornerRadius: Radius.md, style: .continuous))
                .focused($writing)
                .onSubmit(finish)
                .accessibilityIdentifier("canvas.markup.note")
            #if os(macOS)
                // The session behind the picture gets no keys.
                .onAppear { writing = true }
            #endif
            Button(action: finish) {
                HStack(spacing: 6) {
                    if sending { Spinner(size: 12) } else { Image(icon: .send).font(.system(size: 12, weight: .semibold)) }
                    Text("Send to chat", bundle: .module)
                }
            }
            .buttonStyle(.kodosi(.primary, size: .small))
            .disabled(empty)
            .accessibilityIdentifier("canvas.markup.send")
        }
        .padding(.horizontal, 10).padding(.vertical, 8)
    }

    private func draw(on size: CGSize) -> some Gesture {
        DragGesture(minimumDistance: 0)
            .onChanged { touch in
                let point = CGPoint(x: min(max(touch.location.x / size.width, 0), 1), y: min(max(touch.location.y / size.height, 0), 1))
                if began == touch.startLocation, let last = strokes.indices.last {
                    strokes[last].points.append(point)
                } else {
                    began = touch.startLocation
                    strokes.append(MarkupStroke(pen: pen, points: [point]))
                }
            }
            .onEnded { _ in began = nil }
    }

    private func finish() {
        guard !empty, !sending else { return }
        let size = CGSize(width: picture.width, height: picture.height)
        let renderer = ImageRenderer(content: MarkedPicture(picture: picture, strokes: strokes).frame(width: size.width, height: size.height))
        renderer.scale = 1
        if let marked = renderer.cgImage {
            send(marked, note)
        }
    }
}
