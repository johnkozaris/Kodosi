import KodosiDesign
import SwiftUI

/// Which kinds of files open in a viewer.
public struct DocumentSettings: View {
    @Environment(\.theme) private var theme
    @AppStorage(DocumentViewers.storageKey) private var viewers = DocumentViewers()

    public init() {}

    public var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            ListGroup {
                choice("Document viewer", ".docx", .liveDoc, TileTint.blue, $viewers.documents, "document")
                if viewers.documents {
                    choice("Pages", "Shows documents as printed pages", .pages, TileTint.teal, $viewers.documentPages, "document.pages")
                    choice("Dark pages", "When Kodosi is dark", .moon, TileTint.graphite, $viewers.darkDocuments, "document.dark")
                }
            }
            ListGroup {
                choice("Sheet viewer", ".xlsx", .sheet, TileTint.green, $viewers.sheets, "sheet")
                if viewers.sheets {
                    choice("Dark sheets", "When Kodosi is dark", .moon, TileTint.graphite, $viewers.darkSheets, "sheet.dark")
                }
            }
            ListGroup {
                choice("Presentation viewer", ".pptx", .presentation, TileTint.amber, $viewers.presentations, "presentation")
            }
            ListGroup {
                choice("Text viewer", ".txt, .json, .yaml, .toml, .xml", .align, TileTint.graphite, $viewers.texts, "text")
            }
            ListGroup(footer: "Files whose viewer is off show as a preview.") {
                choice("PDF viewer", ".pdf", .doc, TileTint.red, $viewers.pdfs, "pdf")
                if viewers.pdfs {
                    choice("Dark pages", "When Kodosi is dark", .moon, TileTint.graphite, $viewers.darkPdfs, "pdf.dark")
                }
            }
        }
        .animation(theme.motion.spring, value: viewers)
    }

    private func choice(_ title: String.LocalizationValue, _ subtitle: String.LocalizationValue, _ symbol: KodosiIcon, _ tint: Color,
                        _ isOn: Binding<Bool>, _ identifier: String) -> some View
    {
        #if os(macOS)
            let symbol: KodosiIcon? = nil
        #endif
        return SwitchRow(String(localized: title), subtitle: String(localized: subtitle), symbol: symbol, tint: tint, isOn: isOn)
            .transition(AnyTransition.rise)
            .accessibilityIdentifier("settings.documents.\(identifier)")
    }
}
