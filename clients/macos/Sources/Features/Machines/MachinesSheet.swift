import KodosiBridge
import KodosiDesign
import SwiftUI

/// How the Mac draws one of the person's computers. Which they are and what each can do now comes from the runtime.
extension ComputerPower {
    var symbol: KodosiIcon {
        here ? .computerMac : .computer(system)
    }

    var tint: Color {
        here ? TileTint.orange : TileTint.graphite
    }
}

struct MachinesSheet: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.closePanel) private var dismiss
    @Environment(\.theme) private var theme

    var body: some View {
        let machines = deps.power.list
        let shown = machines.first { $0.deviceId == deps.workbench.shownMachine } ?? machines.first
        let listed = machines.count > 1
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Text("Machines").appTextStyle(.title).foregroundStyle(theme.colors.ink)
                Spacer()
                IconButton(title: "Close", symbol: .close, identifier: "panel.machines.close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.leading, 22).padding(.trailing, 14).frame(height: 60)
            HStack(alignment: .top, spacing: 0) {
                if listed {
                    MachineList(machines: machines, shown: shown?.deviceId)
                }
                if let shown {
                    SteadyScrollView {
                        MachinePage(machine: shown).id(shown.deviceId).padding(.horizontal, 22).padding(.bottom, 22)
                    }
                    .scrollBounceBehavior(.basedOnSize)
                    .frame(height: listed ? 600 : 540)
                }
            }
            .frame(height: listed ? 600 : 540, alignment: .top)
        }
        .frame(idealWidth: listed ? 760 : 520, maxWidth: listed ? 760 : 520)
    }
}

private struct MachineList: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Namespace private var pill
    let machines: [ComputerPower]
    let shown: String?

    var body: some View {
        VStack(spacing: 2) {
            ForEach(machines, id: \.deviceId) { machine in
                let selected = machine.deviceId == shown
                Button {
                    deps.workbench.shownMachine = machine.deviceId
                } label: {
                    HStack(spacing: 10) {
                        IconTile(symbol: machine.symbol, tint: machine.tint, size: 26)
                        Text(machine.label).appTextStyle(.body).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                            .foregroundStyle(machine.online ? theme.colors.ink : theme.colors.inkMuted)
                        Spacer(minLength: 6)
                        MachineSign(machine: machine)
                    }
                    .padding(.leading, 10).padding(.trailing, 12).frame(height: 44)
                    .background {
                        if selected {
                            SelectionPill(namespace: pill, radius: Radius.tile)
                        }
                    }
                    .hoverRow(radius: Radius.tile, selected: selected)
                }
                .buttonStyle(.plain)
                .accessibilityValue(Text(verbatim: machine.busy?.label ?? machine.kind ?? ""))
                .accessibilityAddTraits(selected ? .isSelected : [])
                .accessibilityIdentifier("panel.machines.machine.\(machine.deviceId)")
            }
        }
        .padding(6)
        .frame(width: 228)
        .well(Radius.xl)
        .animation(theme.motion.snappy, value: shown)
        .padding(.leading, 14)
    }
}

private struct MachineSign: View {
    @Environment(\.theme) private var theme
    let machine: ComputerPower

    var body: some View {
        if !machine.online {
            Image(icon: machine.away == .asleep ? .asleep : .offline).font(scaled: 11, weight: .semibold)
                .foregroundStyle(theme.colors.inkFaint)
        }
    }
}

private struct MachinePage: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.closePanel) private var dismiss
    @Environment(\.theme) private var theme
    @State private var confirmingSleep = false
    @State private var confirmingTest = false
    let machine: ComputerPower

    private var launcher: LauncherState {
        deps.launcher(for: machine.here ? nil : machine.deviceId)
    }

    private var keepAwake: KeepAwake? {
        machine.keepAwake
    }

    /// The computer as it was when the person was asked, while it can still go to sleep.
    private var ready: ComputerPower? {
        machine.canSleep ? machine : nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            hero
            if let problem = machine.problem {
                VStack(alignment: .leading, spacing: 8) {
                    ErrorNote(message: problem)
                    if machine.checkLocalNetwork == true {
                        Button("Open System Settings") { Privacy.open(.localNetwork) }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                            .accessibilityIdentifier("panel.machines.localNetwork")
                    }
                }
                .transition(AnyTransition.rise)
            }
            let wakes = machine.wakes
            if keepAwake != nil || wakes != nil {
                ListGroup {
                    if let keepAwake {
                        ListRow(String(localized: "Stay awake"),
                                subtitle: keepAwake == .always ? String(localized: "On battery, only while agents work.") : nil,
                                symbol: .awake, tint: TileTint.orange)
                        {
                            SegmentedPill(selection: Binding(get: { keepAwake }, set: keep), options: [
                                SegmentOption(value: KeepAwake.agents, title: String(localized: "While agents work")),
                                SegmentOption(value: KeepAwake.always, title: String(localized: "Always")),
                                SegmentOption(value: KeepAwake.never, title: String(localized: "Never")),
                            ], compact: true, identifier: "panel.machines.keepAwake")
                                .fixedSize()
                                .disabled(!machine.here && ready == nil)
                        }
                        .wholeSubtitle()
                    }
                    if let wakes {
                        WakeRow(wakes: wakes, note: machine.note, check: ready?.canTest == true ? { confirmingTest = true } : nil)
                            .accessibilityIdentifier("panel.machines.wakes")
                    }
                }
            }
            if machine.online {
                MachineAgentsSection(launcher: launcher, runInSession: run)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .buttonStyle(.kodosi(.secondary))
        .animation(theme.motion.fade, value: machine.problem != nil)
        .animation(theme.motion.fade, value: launcher.agents)
        .task(id: "\(machine.deviceId) \(machine.online)") {
            if machine.online { await launcher.look(updates: true) }
        }
        .onChange(of: ready) {
            confirmingSleep = false
            confirmingTest = false
        }
        .confirmationDialog("Put \(machine.label) to sleep?", isPresented: $confirmingSleep, titleVisibility: .visible) {
            Button("Sleep") {
                if let ready {
                    deps.power.sleep(ready)
                }
            }
            .accessibilityIdentifier("panel.machines.confirmSleep")
        } message: {
            Text(verbatim: [String(localized: "Its sessions pause until it wakes."), machine.sleepWarning].compactMap(\.self)
                .joined(separator: "\n\n"))
        }
        .confirmationDialog("Check that \(machine.label) wakes from sleep?", isPresented: $confirmingTest, titleVisibility: .visible) {
            Button("Check") {
                if let ready {
                    deps.power.testWake(ready)
                }
            }
            .accessibilityIdentifier("panel.machines.confirmTestWake")
        } message: {
            Text("Kodosi puts it to sleep, then wakes it.")
        }
    }

    private func run(_ command: String) {
        dismiss()
        deps.openSession(SessionStart(
            directory: machine.here ? deps.settings.lastWorkingDir : nil, computer: machine.here ? nil : machine.deviceId, command: command,
        ))
    }

    private var hero: some View {
        HStack(spacing: 14) {
            IconTile(symbol: machine.symbol, tint: machine.tint, size: 44)
            VStack(alignment: .leading, spacing: 2) {
                Text(machine.label).appTextStyle(.title).foregroundStyle(theme.colors.ink).lineLimit(1).truncationMode(.middle)
                if let kind = machine.kind {
                    Text(verbatim: kind).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
            }
            Spacer(minLength: 12)
            powerKey
        }
    }

    @ContentBuilder
    private var powerKey: some View {
        if let busy = machine.busy {
            HStack(spacing: 8) {
                BreathingDot(color: theme.colors.glowOrange)
                Text(verbatim: busy.label).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            }
            .accessibilityIdentifier("panel.machines.busy")
        } else if machine.canWake {
            Button("Wake") { deps.power.wake(machine.deviceId) }
                .buttonStyle(.kodosi(.primary))
                .accessibilityIdentifier("panel.machines.wake")
        } else if ready != nil {
            Button("Sleep…") { confirmingSleep = true }
                .accessibilityIdentifier("panel.machines.sleep")
        }
    }

    private func keep(_ choice: KeepAwake) {
        if machine.here {
            deps.power.keepAwake(choice)
        } else {
            deps.power.keepAwake(choice, on: machine.deviceId)
        }
    }
}
