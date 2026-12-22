import KodosiBridge
import KodosiDesign
import SwiftUI

struct GeneralSettingsView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.accessibilityReduceMotion) private var systemReducesMotion
    @AppStorage(ThemePreference.storageKey) private var themePreference = ThemePreference.defaultValue
    @AppStorage(MotionPreference.storageKey) private var reducesMotion = false
    @AppStorage(TextSize.storageKey) private var textSize = TextSize.normal.rawValue
    @AppStorage(AppFont.storageKey) private var appFont = AppFont.system.rawValue

    private var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
    }

    private var updatesNote: String {
        if !deps.updater.configured {
            return String(localized: "This build of Kodosi does not update itself.")
        }
        return deps.updater.automatic
            ? String(localized: "Kodosi installs updates while nobody is using it.")
            : String(localized: "Kodosi asks before it downloads an update.")
    }

    private var closeNote: String {
        deps.settings.keepRunning
            ? String(localized: "Your sessions keep running, and Kodosi stays in the menu bar.")
            : String(localized: "Closing the window quits Kodosi and stops your sessions until it opens again.")
    }

    private var canvasNote: String {
        deps.settings.opensCanvas
            ? String(localized: "The canvas opens when an agent shows or changes something on it, unless you closed it.")
            : String(localized: "You open the canvas yourself. Its keys show what is new.")
    }

    private var languageNote: String? {
        let next = deps.settings.nextLanguage
        return next == AppLanguage.current ? nil : String(localized: "Quit and reopen Kodosi to switch to \(AppLanguage.name(of: next)).")
    }

    private var keepsRunning: Binding<Bool> {
        Binding { deps.settings.keepRunning } set: { keeps in
            deps.settings.keepRunning = keeps
            deps.settings.keepRunningChosen = true
        }
    }

    private var groupsUnreads: Binding<Bool> {
        Binding { deps.workbench.groupUnreads } set: { deps.workbench.setGroupUnreads($0, sessions: deps.sessions.entries) }
    }

    var body: some View {
        @Bindable var updater = deps.updater
        @Bindable var settings = deps.settings
        VStack(alignment: .leading, spacing: 22) {
            ListGroup(title: "Look") {
                ListRow(String(localized: "Appearance")) {
                    SegmentedPill(selection: $themePreference, options: [
                        SegmentOption(value: .system, title: String(localized: "Auto")),
                        SegmentOption(value: .light, title: String(localized: "Light"), symbol: .sun),
                        SegmentOption(value: .dark, title: String(localized: "Dark"), symbol: .moon),
                    ], compact: true, identifier: "settings.appearance")
                        .fittingSettingsRow("Appearance")
                }
                ListRow(String(localized: "Text size")) {
                    SegmentedPill(selection: $textSize, options: TextSize.allCases.map {
                        SegmentOption(value: $0.rawValue, title: $0.label)
                    }, compact: true, identifier: "settings.textSize")
                        .fittingSettingsRow("Text size")
                }
                ListRow(String(localized: "App font")) {
                    SegmentedPill(selection: $appFont, options: [
                        SegmentOption(value: AppFont.system.rawValue, title: String(localized: "System")),
                        SegmentOption(value: AppFont.kodosi.rawValue, title: "Kodosi"),
                    ], compact: true, identifier: "settings.appFont")
                        .fittingSettingsRow("App font")
                }
                SwitchRow(String(localized: "Reduce motion"), subtitle: systemReducesMotion ? String(localized: "On in System Settings") : nil,
                          isOn: systemReducesMotion ? .constant(true) : $reducesMotion)
                    .disabled(systemReducesMotion)
                    .accessibilityIdentifier("settings.reduceMotion")
            }
            ListGroup(title: "Language and window") {
                ListRow(String(localized: "Language"), subtitle: languageNote) {
                    MenuPicker(
                        title: "Language",
                        selection: $settings.language,
                        values: [nil] + AppLanguage.choices.map(\.tag),
                        label: { tag in tag.map(AppLanguage.name(of:)) ?? String(localized: "Same as macOS") },
                        identifier: "settings.language",
                    )
                }
                SwitchRow(String(localized: "Keep running when the window closes"), subtitle: closeNote, isOn: keepsRunning)
                    .accessibilityIdentifier("settings.keepRunning")
                SwitchRow(String(localized: "Group unread sessions below Projects"), isOn: groupsUnreads)
                    .accessibilityIdentifier("settings.groupUnreads")
                SwitchRow(String(localized: "Open the canvas by itself"), subtitle: canvasNote, isOn: $settings.opensCanvas)
                    .accessibilityIdentifier("settings.opensCanvas")
            }
            if deps.account.isReady {
                SpeechSettings().id(deps.accountEpoch)
            }
            ThisMacSettings()
            ListGroup(title: "About") {
                ListRow(String(localized: "Version"), subtitle: version) {
                    Button(updater.actionTitle) { updater.restart() }
                        .disabled(!updater.canAct)
                        .accessibilityIdentifier("settings.updates.check")
                }
                SwitchRow(String(localized: "Update automatically"), subtitle: updatesNote, isOn: $updater.automatic)
                    .disabled(!updater.canAct)
                    .accessibilityIdentifier("settings.updates.automatic")
                AboutLinks()
            }
        }
    }
}

private extension TextSize {
    var label: String {
        switch self {
        case .small: String(localized: "Small")
        case .normal: String(localized: "Normal")
        case .large: String(localized: "Large")
        case .larger: String(localized: "Larger (after Large)", defaultValue: "Larger")
        }
    }
}
