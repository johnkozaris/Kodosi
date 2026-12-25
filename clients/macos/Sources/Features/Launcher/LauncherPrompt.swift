import KodosiApp
import KodosiBridge
import KodosiDesign
import SwiftUI

/// The first words for the agent, the command of a plain terminal, or how a missing agent gets installed.
struct LauncherPrompt: View {
    @Environment(\.theme) private var theme
    @Bindable var new: NewSession
    let focusRequest: Int
    let submit: () -> Void

    var body: some View {
        let font = Font(ComposerTextField.commandFont(theme) as CTFont)
        if let info = new.agent, !info.installed {
            HStack(spacing: 6) {
                Text(verbatim: "❯").foregroundStyle(theme.colors.accent)
                Text(verbatim: info.install).foregroundStyle(theme.colors.inkMuted).lineLimit(2)
                CursorBlock(width: 9, height: 18, blink: .typing).id(info.install)
            }
            .font(font)
        } else if let info = new.agent {
            ComposerTextField(
                text: $new.prompt, placeholder: String(localized: "Ask \(info.kind.label)…"), style: .prompt, maxLines: 9,
                identifier: "launcher.prompt", accessibilityLabel: String(localized: "First prompt"),
                focusRequest: .init(focusRequest), onSubmit: submit,
            )
        } else {
            HStack(alignment: .top, spacing: 7) {
                Text(verbatim: "❯")
                    .font(font)
                    .foregroundStyle(theme.colors.accent)
                    .controlHeight(ComposerTextField.launcherRowHeight)
                    .accessibilityHidden(true)
                ComposerTextField(
                    text: $new.command, placeholder: String(localized: "Type a command"), style: .command, maxLines: 5,
                    identifier: "launcher.prompt", accessibilityLabel: String(localized: "Command"),
                    focusRequest: .init(focusRequest), onSubmit: submit,
                )
            }
        }
    }
}
