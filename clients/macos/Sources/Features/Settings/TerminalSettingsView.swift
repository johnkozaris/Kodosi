import CoreText
import KodosiDesign
import KodosiTerminalSessions
import SwiftUI

struct TerminalSettingsView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var draft = DesktopSettings.TerminalSettings.defaults
    @State private var families: [String] = []
    @AppStorage(SummaryFirst.storageKey) private var summaryFirst = false

    private var changed: Bool {
        draft.normalized() != deps.settings.terminalSettings
    }

    /// The line height in hundredths, so that its keys step in exact values.
    private static let lineHeights = Int(DesktopSettings.TerminalDefaults.lineHeightRange.lowerBound * 100)
        ... Int(DesktopSettings.TerminalDefaults.lineHeightRange.upperBound * 100)

    private var lineHeightHundredths: Binding<Int> {
        Binding { Int((draft.lineHeight * 100).rounded()) } set: { draft.lineHeight = Double($0) / 100 }
    }

    private func setBranchFolder(_ folder: String?) {
        deps.settings.branchFolder = folder
        deps.settings.save()
    }

    var body: some View {
        @Bindable var settings = deps.settings
        VStack(alignment: .leading, spacing: 22) {
            TerminalPreview(family: draft.fontFamily, size: CGFloat(draft.fontSize), lineHeight: draft.lineHeight,
                            cursor: draft.cursorStyle.preview, blinks: draft.cursorBlink)
                .terminalScope(deps.terminalLook)
            ListGroup(title: "Text") {
                ListRow(String(localized: "Font")) {
                    MenuPicker(title: "Font", selection: $draft.fontFamily, values: families, label: { $0 }, identifier: "settings.terminal.font")
                }
                ListRow(String(localized: "Size")) {
                    KodosiStepper(title: "Font size", value: $draft.fontSize, range: DesktopSettings.TerminalDefaults.fontSizeRange)
                }
                ListRow(String(localized: "Line height")) {
                    KodosiStepper(title: "Line height", value: lineHeightHundredths, range: Self.lineHeights, step: 5) {
                        (Double($0) / 100).formatted(.number.precision(.fractionLength(2)))
                    }
                }
            }
            ListGroup(title: "Cursor and scrollback") {
                ListRow(String(localized: "Cursor")) {
                    SegmentedPill(selection: $draft.cursorStyle, options: DesktopSettings.CursorStyle.allCases.map {
                        SegmentOption(value: $0, title: $0.label)
                    }, compact: true, identifier: "settings.terminal.cursor")
                        .fittingSettingsRow("Cursor")
                }
                SwitchRow(String(localized: "Blink the cursor"), isOn: $draft.cursorBlink)
                ListRow(String(localized: "Scrollback"), subtitle: String(localized: "Lines kept for each terminal")) {
                    KodosiStepper(title: "Scrollback lines", value: $draft.scrollbackLines,
                                  range: DesktopSettings.TerminalDefaults.scrollbackRange, step: 1000)
                }
            }
            if changed {
                HStack(spacing: 8) {
                    Spacer()
                    Button("Revert") { draft = deps.settings.terminalSettings }.buttonStyle(.kodosi(.ghost))
                    Button("Apply to all terminals") {
                        draft = deps.settings.commitTerminalSettings(draft)
                        deps.terminalManager.restyle()
                    }
                    .buttonStyle(.kodosi(.primary))
                    .accessibilityIdentifier("settings.terminal.apply")
                }
                .transition(.opacity)
            }
            ListGroup(title: "Look") {
                SwitchRow(String(localized: "Keep terminals dark"), isOn: $settings.keepsTerminalsDark)
                    .accessibilityIdentifier("settings.terminal.keepDark")
                ListRow(String(localized: "Title")) {
                    SegmentedPill(selection: $summaryFirst, options: [
                        SegmentOption(value: false, title: String(localized: "Name")),
                        SegmentOption(value: true, title: String(localized: "Summary")),
                    ], compact: true, identifier: "settings.terminal.title")
                        .fittingSettingsRow("Title")
                }
            }
            ListGroup(footer: "A session on a new branch gets its own folder. When the session ends, Kodosi deletes it if nothing changed.") {
                ListRow(String(localized: "Branch folders"), subtitle: deps.settings.branchFolder ?? String(localized: "Beside the repository"),
                        monoSubtitle: deps.settings.branchFolder != nil)
                {
                    if deps.settings.branchFolder != nil {
                        Button("Beside the repository") { setBranchFolder(nil) }.buttonStyle(.kodosi(.ghost, size: .small))
                    }
                    Button("Choose…") {
                        Task {
                            if let folder = await pickWorkingDirectory(initialDirectory: deps.settings.branchFolder,
                                                                       message: String(localized: "Choose a folder for new branches"))
                            {
                                setBranchFolder(folder)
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
            families = Array(Set(fixed + [draft.fontFamily, DesktopSettings.TerminalDefaults.fontFamily])).sorted()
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

private extension DesktopSettings.CursorStyle {
    var preview: TerminalPreview.Cursor {
        switch self {
        case .block: .block
        case .bar: .bar
        case .underline: .underline
        }
    }
}
