import KodosiDesign
import SwiftUI

struct DocumentSettingsView: View {
    @Environment(\.theme) private var theme
    @AppStorage(DocumentViewers.storageKey) private var viewers = DocumentViewers()

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            ListGroup {
                choice("Document viewer", ".docx", isOn: $viewers.documents)
                    .accessibilityIdentifier("settings.documents.document")
                if viewers.documents {
                    choice("Pages", "Shows documents as printed pages", isOn: $viewers.documentPages)
                        .accessibilityIdentifier("settings.documents.document.pages")
                    choice("Dark pages", "When Kodosi is dark", isOn: $viewers.darkDocuments)
                        .accessibilityIdentifier("settings.documents.document.dark")
                }
            }
            ListGroup {
                choice("Sheet viewer", ".xlsx", isOn: $viewers.sheets)
                    .accessibilityIdentifier("settings.documents.sheet")
                if viewers.sheets {
                    choice("Dark sheets", "When Kodosi is dark", isOn: $viewers.darkSheets)
                        .accessibilityIdentifier("settings.documents.sheet.dark")
                }
            }
            ListGroup {
                choice("Presentation viewer", ".pptx", isOn: $viewers.presentations)
                    .accessibilityIdentifier("settings.documents.presentation")
            }
            ListGroup {
                choice("Text viewer", ".txt, .json, .yaml, .toml, .xml", isOn: $viewers.texts)
                    .accessibilityIdentifier("settings.documents.text")
            }
            ListGroup(footer: "Files whose viewer is off show as a preview.") {
                choice("PDF viewer", ".pdf", isOn: $viewers.pdfs)
                    .accessibilityIdentifier("settings.documents.pdf")
                if viewers.pdfs {
                    choice("Dark pages", "When Kodosi is dark", isOn: $viewers.darkPdfs)
                        .accessibilityIdentifier("settings.documents.pdf.dark")
                }
            }
        }
        .animation(theme.motion.spring, value: viewers)
    }

    private func choice(_ title: String.LocalizationValue, _ subtitle: String.LocalizationValue, isOn: Binding<Bool>) -> some View {
        SwitchRow(String(localized: title), subtitle: String(localized: subtitle), isOn: isOn).transition(AnyTransition.rise)
    }
}
