import CoreText
import KodosiApp
import KodosiDesign
import KodosiTerminal
import KodosiTerminalSessions
import SwiftUI

struct TerminalSettingsView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var draft = DesktopSettings.TerminalSettings()
    @State private var families: [String] = []
    @AppStorage(SummaryFirst.storageKey) private var summaryFirst = false

    private var changed: Bool {
        draft.normalized() != deps.settings.terminalSettings
    }

    /// The line height in hundredths, so that its keys step in exact values.
    private static let lineHeights = Int(DesktopSettings.TerminalSettings.lineHeights.lowerBound * 100)
        ... Int(DesktopSettings.TerminalSettings.lineHeights.upperBound * 100)

    private var lineHeightHundredths: Binding<Int> {
        Binding { Int((draft.lineHeight * 100).rounded()) } set: { draft.lineHeight = Double($0) / 100 }
    }

    var body: some View {
        @Bindable var settings = deps.settings
        VStack(alignment: .leading, spacing: 22) {
            TerminalPreview(family: draft.fontFamily, size: CGFloat(draft.fontSize), lineHeight: draft.lineHeight,
                            cursor: draft.cursorStyle, blinks: draft.cursorBlink)
                .terminalScope(deps.look.terminals)
            ListGroup(title: "Text") {
                ListRow(String(localized: "Font"), symbol: .textFormat, tint: TileTint.graphite) {
                    MenuPicker(title: "Font", selection: $draft.fontFamily, values: families, label: { $0 }, identifier: "settings.terminal.font")
                }
                ListRow(String(localized: "Size"), symbol: .textSize, tint: TileTint.teal) {
                    KodosiStepper(title: "Font size", value: $draft.fontSize, range: DesktopSettings.TerminalSettings.fontSizes)
                }
                ListRow(String(localized: "Line height"), symbol: .lines, tint: TileTint.blue) {
                    KodosiStepper(title: "Line height", value: lineHeightHundredths, range: Self.lineHeights, step: 5) {
                        (Double($0) / 100).formatted(.number.precision(.fractionLength(2)))
                    }
                }
            }
            ListGroup(title: "Cursor and scrollback") {
                ChoiceSetting(String(localized: "Cursor"), symbol: .terminal, tint: TileTint.graphite, selection: $draft.cursorStyle, options: TerminalCursorStyle.allCases.map {
                    SegmentOption(value: $0, title: $0.label)
                }, identifier: "settings.terminal.cursor")
                SwitchRow(String(localized: "Blink the cursor"), symbol: .eye, tint: TileTint.purple, isOn: $draft.cursorBlink)
                ListRow(String(localized: "Scrollback"), subtitle: String(localized: "Lines kept for each terminal"), symbol: .history, tint: TileTint.teal) {
                    KodosiStepper(title: "Scrollback lines", value: $draft.scrollbackLines,
                                  range: DesktopSettings.TerminalSettings.scrollbacks, step: 1000)
                }
            }
            if changed {
                HStack(spacing: 8) {
                    Spacer()
                    Button("Revert") { draft = deps.settings.terminalSettings }.buttonStyle(.kodosi(.ghost))
                    Button("Apply to all terminals") {
                        draft = deps.settings.commitTerminalSettings(draft)
                        deps.sessions.live.restyle()
                    }
                    .buttonStyle(.kodosi(.primary))
                    .accessibilityIdentifier("settings.terminal.apply")
                }
                .transition(.opacity)
            }
            ListGroup(title: "Look") {
                SwitchRow(String(localized: "Keep terminals dark"), symbol: .moon, tint: TileTint.graphite, isOn: $settings.keepsTerminalsDark)
                    .accessibilityIdentifier("settings.terminal.keepDark")
                ChoiceSetting(String(localized: "Title"), symbol: .title, tint: TileTint.blue, selection: $summaryFirst, options: [
                    SegmentOption(value: false, title: String(localized: "Name")),
                    SegmentOption(value: true, title: String(localized: "Summary")),
                ], identifier: "settings.terminal.title")
            }
            ListGroup(footer: "A session on a new branch gets its own folder. When the session ends, Kodosi deletes it if nothing changed.") {
                ListRow(String(localized: "Branch folders"), subtitle: deps.settings.branchFolder ?? String(localized: "Beside the repository"),
                        monoSubtitle: deps.settings.branchFolder != nil, symbol: .branch, tint: TileTint.purple)
                {
                    if deps.settings.branchFolder != nil {
                        Button("Beside the repository") { deps.settings.branchFolder = nil }.buttonStyle(.kodosi(.ghost, size: .small))
                    }
                    Button("Choose…") {
                        Task {
                            if let folder = await pickWorkingDirectory(initialDirectory: deps.settings.branchFolder,
                                                                       message: String(localized: "Choose a folder for new branches"))
                            {
                                deps.settings.branchFolder = folder
                            }
                        }
                    }
                    .buttonStyle(.kodosi(.secondary, size: .small)).accessibilityIdentifier("settings.terminal.branchFolder")
                }
            }
        }
        .animation(theme.motion.snappy, value: changed)
        .onAppear { draft = deps.settings.terminalSettings }
        .task {
            let fixed = await Self.monospacedFamilies()
            families = Array(Set(fixed + [draft.fontFamily, DesktopSettings.TerminalSettings.ownFont])).sorted()
        }
    }

    @concurrent
    private static func monospacedFamilies() async -> [String] {
        let monospaced = CTFontDescriptorCreateWithAttributes([
            kCTFontTraitsAttribute: [kCTFontSymbolicTrait: CTFontSymbolicTraits.traitMonoSpace.rawValue],
        ] as CFDictionary)
        let faces = CTFontDescriptorCreateMatchingFontDescriptors(monospaced, nil) as? [CTFontDescriptor] ?? []
        return Array(Set(faces.compactMap { CTFontDescriptorCopyAttribute($0, kCTFontFamilyNameAttribute) as? String }))
    }
}

private extension TerminalCursorStyle {
    var label: String {
        switch self {
        case .block: String(localized: "Block (cursor)", defaultValue: "Block")
        case .bar: String(localized: "Bar")
        case .underline: String(localized: "Underline")
        }
    }
}

struct KodosiStepper: View {
    @Environment(\.theme) private var theme
    let title: LocalizedStringKey
    @Binding var value: Int
    let range: ClosedRange<Int>
    var step = 1
    /// How the value reads, for a value that is not counted in whole numbers.
    var label: (Int) -> String = { $0.formatted() }

    var body: some View {
        HStack(spacing: 2) {
            IconButton(title: "Decrease", symbol: .remove, identifier: "stepper.decrease", size: 26) {
                value = max(range.lowerBound, value - step)
            }.disabled(value <= range.lowerBound)
            Text(label(value)).appTextStyle(.subhead).monospacedDigit()
                .foregroundStyle(theme.colors.ink)
                .frame(minWidth: 52)
            IconButton(title: "Increase", symbol: .add, identifier: "stepper.increase", size: 26) {
                value = min(range.upperBound, value + step)
            }.disabled(value >= range.upperBound)
        }
        .padding(3)
        .wellCapsule()
        .animation(theme.motion.snappy, value: value)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(title))
    }
}
