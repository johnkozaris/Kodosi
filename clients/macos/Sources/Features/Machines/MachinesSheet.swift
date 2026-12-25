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
