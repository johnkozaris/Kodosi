import KodosiBridge
import SwiftUI
#if os(macOS)
    import AppKit
#endif

private struct TakeoverMark: View {
    @Environment(\.theme) private var theme
    let live: Takeover

    var body: some View {
        let working = live.feedback == .checking || live.microphone && !live.listening
        let level = live.listening ? live.level : 0
        let scale = working ? 0.94 : 1 + 0.12 * level
        Image("KodosiMark", bundle: .module).renderingMode(.original).resizable().interpolation(.high).scaledToFit()
            .frame(width: 20, height: 20)
            .scaleEffect(theme.motion.loops ? scale : 1)
            .animation(theme.motion.snappy, value: scale)
            .frame(width: 30, height: 30)
            .overlay {
                if working { LightRim(.working, cornerRadius: Radius.md, lineWidth: 1.5) }
            }
            .animation(theme.motion.fade, value: working)
            .accessibilityHidden(true)
    }
}

public struct TakeoverKey: View {
    @Environment(\.theme) private var theme
    @Environment(\.closePanel) private var close
    @State private var hovered = false
    private let tools: DesktopTools
    @State private var choosing = false
    private let flyout: Binding<Bool>?
    private var inMenu: Bool { flyout != nil }

    public init(_ tools: DesktopTools, flyout: Binding<Bool>? = nil) {
        self.tools = tools
        self.flyout = flyout
    }

    private var control: DesktopControl { tools.control }
    private var title: Text { Text("Takeover", bundle: .module) }

    public var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            if control.canStartTakeover {
                if control.decisions {
                    #if os(macOS)
                        if let flyout {
                            Button { flyout.wrappedValue.toggle() } label: { face }
                                .buttonStyle(.plain)
                                .onHover { if $0 { flyout.wrappedValue = true } }
                                .kodosiFlyout(isPresented: flyout.wrappedValue) { choices }
                        } else {
                            picker
                        }
                    #else
                        picker
                    #endif
                } else if Takeover.appleAvailable {
                    Button { start(.apple) } label: { face }.buttonStyle(PressScaleStyle())
                }
            }
            if inMenu, let error = control.failure, control.state == nil {
                Text(verbatim: error).appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
                    .fixedSize(horizontal: false, vertical: true).frame(width: 210).padding(8)
            }
        }
        .fixedSize(horizontal: !inMenu, vertical: true)
        .disabled(control.changing)
        .onHover { hovered = $0 }
        .onChange(of: control.takeover != nil) { _, active in if active, inMenu { close() } }
        .onDisappear { if inMenu { control.failure = nil } }
        .accessibilityHidden(!control.canStartTakeover || !control.decisions && !Takeover.appleAvailable)
        .accessibilityLabel(title).accessibilityIdentifier("desktop.takeover")
        .kodosiPopover(isPresented: Binding(
            get: { !inMenu && control.failure != nil && control.state == nil },
            set: { if !$0 { control.failure = nil } },
        )) {
            Text(verbatim: control.failure ?? "").appTextStyle(.footnote)
                .fixedSize(horizontal: false, vertical: true).frame(width: 260).padding(14)
        }
        .task(id: [tools.session.incarnationId, tools.session.program, tools.session.programAccount?.description, tools.session.programOutside?.description]) {
            if tools.session.program == "copilot" || tools.session.isDosi { await control.checkDecisions() }
        }
    }

    private var picker: some View {
        Button { choosing.toggle() } label: { face }
            .buttonStyle(PressScaleStyle())
            .kodosiPopover(isPresented: $choosing) { choices }
    }

    private var choices: some View {
        VStack(alignment: .leading, spacing: 2) {
            title.appTextStyle(.footnote).fontWeight(.semibold).foregroundStyle(theme.colors.inkMuted).padding(8)
            if Takeover.appleAvailable {
                choice(.apple, "Apple Intelligence", "Stays on this device.")
            }
            choice(.copilot, "Copilot", "Unmatched phrases and control names go to Copilot and use your plan.")
        }
        .padding(6).frame(width: 296)
    }

    private func choice(_ model: Takeover.Model, _ name: String, _ detail: LocalizedStringKey) -> some View {
        Button { start(model) } label: {
            HStack(alignment: .top, spacing: 10) {
                if model == .apple {
                    IconTile(symbol: .wand, tint: TileTint.blue, size: 22)
                } else {
                    AgentMark(kind: .copilot)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text(verbatim: name).appTextStyle(.body).fontWeight(.medium)
                    Text(detail, bundle: .module).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .lineLimit(nil).fixedSize(horizontal: false, vertical: true)
                }
            }
            .foregroundStyle(theme.colors.ink).multilineTextAlignment(.leading)
            .frame(maxWidth: .infinity, alignment: .leading).padding(8).hoverRow()
        }
        .buttonStyle(.plain)
    }

    @ContentBuilder
    private var face: some View {
        if inMenu {
            HStack(spacing: 9) {
                Image(icon: .window).font(scaled: 12.5, weight: .semibold)
                    .foregroundStyle(hovered ? theme.colors.ink : theme.colors.inkMuted).frame(width: 18)
                title.font(scaled: 13, weight: .medium).foregroundStyle(theme.colors.ink).lineLimit(1)
                Spacer(minLength: 8)
                if control.decisions {
                    Image(icon: .chevronRight).font(scaled: 9, weight: .bold).foregroundStyle(theme.colors.inkFaint)
                }
            }
            .padding(.horizontal, 8).frame(height: 30).menuRowFace(lit: hovered || flyout?.wrappedValue == true)
        } else {
            IconButtonFace(symbol: .window, size: 34, hovered: hovered).touchTarget().tip(title)
        }
    }

    private func start(_ model: Takeover.Model) {
        choosing = false
        flyout?.wrappedValue = false
        #if os(macOS)
            if control.here, control.state == nil {
                control.startTakeover(model, front: Self.frontWindow())
                return
            }
        #endif
        control.startTakeover(model)
    }

    #if os(macOS)
        private static func frontWindow() -> (UInt32, UInt32)? {
            let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]]
            for window in windows ?? [] {
                guard window[kCGWindowLayer as String] as? Int == 0,
                      let id = window[kCGWindowNumber as String] as? UInt32,
                      let pid = window[kCGWindowOwnerPID as String] as? Int32, pid > 0,
                      pid != ProcessInfo.processInfo.processIdentifier,
                      let bounds = window[kCGWindowBounds as String] as? NSDictionary,
                      let frame = CGRect(dictionaryRepresentation: bounds), frame.width >= 64, frame.height >= 64 else { continue }
                return (UInt32(pid), id)
            }
            return nil
        }
    #endif
}

struct TakeoverBar: View {
    @Environment(\.theme) private var theme
    @Environment(\.meetingUsesMicrophone) private var meetingUsesMicrophone
    @Environment(\.onScreen) private var onScreen
    let live: Takeover
    let window: String?
    @State private var draft = ""
    @State private var canListen = false
    @FocusState private var typing: Bool
    private var hasWords: Bool { !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        HStack(spacing: 8) {
            TakeoverMark(live: live)
            VStack(alignment: .leading, spacing: 2) {
                if live.microphone {
                    Group {
                        if !live.words.isEmpty {
                            Text(verbatim: live.words).truncationMode(.head)
                        } else if live.listening {
                            Text("Listening", bundle: .module)
                        } else {
                            Text("Getting ready", bundle: .module)
                        }
                    }.appTextStyle(.body)
                } else {
                    TextField(String(), text: $draft, prompt: Text("Tell me what to do", bundle: .module))
                        .textFieldStyle(.plain).appTextStyle(.body).focused($typing)
                        .onSubmit(send).accessibilityIdentifier("takeover.command")
                        .accessibilityLabel(Text("Takeover", bundle: .module))
                        .onChange(of: draft) { _, text in if !text.isEmpty { live.editing() } }
                }
                feedback.appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                    .accessibilityIdentifier("takeover.feedback")
            }
            .lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
            if hasWords, !live.microphone {
                SendKey(enabled: true, size: 28, action: send)
                    .accessibilityLabel(Text("Send", bundle: .module)).accessibilityIdentifier("takeover.send")
            } else if live.feedback == .checking {
                StopKey(size: 28, tint: theme.colors.danger, action: live.cancel)
                    .accessibilityIdentifier("takeover.cancel")
            }
            if canListen, !meetingUsesMicrophone {
                IconButton(title: live.microphone ? "Stop talking" : "Start listening", bundle: .module,
                           symbol: .mic, identifier: "takeover.mic", active: live.microphone)
                {
                    if live.microphone {
                        live.mute()
                        typing = true
                    } else {
                        typing = false
                        live.listen(WindowMicrophone())
                    }
                }
                #if os(macOS)
                .keyboardShortcut("d", modifiers: .command)
                #endif
            }
            IconButton(title: "Close", bundle: .module, symbol: .close, identifier: "takeover.close", action: live.close)
        }
        .foregroundStyle(theme.colors.ink)
        .padding(.leading, 9).padding(.trailing, 7).padding(.vertical, 8)
        .raised(Radius.lg, fill: theme.colors.lifted)
        .task {
            #if os(macOS)
                typing = true
            #endif
            canListen = await TalkListener.available()
        }
        .onChange(of: onScreen && !meetingUsesMicrophone) { _, visible in if !visible { live.mute() } }
        #if os(macOS)
            .onChange(of: live.microphone) { _, active in typing = !active }
        #endif
            .onDisappear { live.mute() }
    }

    private func send() {
        guard hasWords else { return }
        live.submit(draft)
        draft = ""
        typing = true
    }

    @ContentBuilder
    private var feedback: some View {
        if let problem = live.problem {
            Text(verbatim: problem).foregroundStyle(theme.colors.caution)
        } else {
            switch live.feedback {
            case .ready: Text(verbatim: window ?? "Kodosi").truncationMode(.middle)
            case .checking: Text("Checking…", bundle: .module)
            case let .pointed(name), let .sent(name): Text(verbatim: name)
            case let .verified(name): Label { Text(verbatim: name) } icon: { Image(icon: .check).foregroundStyle(theme.colors.ready) }
            case .notConfirmed: Text("Not confirmed", bundle: .module)
            case .noMatch: Text("No matching control", bundle: .module)
            }
        }
    }
}

@MainActor
private final class WindowMicrophone: TakeoverInput {
    private let microphone = TalkMicrophone()
    private var opening: Task<Void, Never>?
    private var listener: TalkListener?
    private weak var active: Takeover?

    func start(_ voice: Takeover) {
        guard !TalkMicrophone.claimed else {
            return voice.mute(problem: String(localized: "The microphone is in use.", bundle: .module))
        }
        active = voice
        let earlier = microphone.claim { [weak self] in self?.active?.mute() }
        opening = Task { [self, meter = voice.meter] in
            await earlier?.value
            guard !Task.isCancelled else { return }
            do {
                let input = try await TalkListener.open(
                    names: [String(localized: "Cancel", bundle: .module), String(localized: "Stop control", bundle: .module)],
                    heard: { [weak self] in self?.active?.hear($0, at: Date()) },
                    loudness: { [weak self] in self?.active?.sound($0, at: Date()) },
                    ended: { [weak self] _ in self?.active?.mute() },
                    meter: meter.take,
                )
                guard !Task.isCancelled else { return await input.stop() }
                listener = input
                active?.started()
            } catch TalkInputFailure.microphoneDenied {
                #if os(macOS)
                    active?.mute(problem: String(localized: "Allow the microphone for Kodosi in System Settings.", bundle: .module))
                #else
                    active?.mute(problem: String(localized: "Allow the microphone for Kodosi in Settings.", bundle: .module))
                #endif
            } catch {
                active?.mute(problem: String(localized: "Kodosi couldn't start listening.", bundle: .module))
            }
        }
    }

    func settle() async {
        await listener?.settle()
    }

    func stop() {
        active = nil
        guard let opening else { return }
        opening.cancel()
        microphone.release { [listener] in
            await opening.value
            await listener?.stop()
        }
        self.opening = nil
        listener = nil
    }
}
