import Foundation
import KodosiBridge

/// Which kinds of files open in a viewer, and how.
@dynamicMemberLookup
public struct DocumentViewers: KeptAsText, Sendable {
    public struct Choices: Codable, Equatable, Sendable {
        public var documents = true
        public var documentPages = true
        public var darkDocuments = false
        public var sheets = true
        public var darkSheets = true
        public var presentations = true
        public var pdfs = true
        public var darkPdfs = false
        public var texts = true

        public init() {}
    }

    public static let storageKey = "documentViewers"

    public private(set) var kept: Choices

    public init(kept: Choices = Choices()) {
        self.kept = kept
    }

    public subscript(dynamicMember choice: WritableKeyPath<Choices, Bool>) -> Bool {
        get { kept[keyPath: choice] }
        set { kept[keyPath: choice] = newValue }
    }

    public func shows(_ view: CanvasItem.View) -> Bool {
        switch view {
        case .docx: kept.documents
        case .xlsx: kept.sheets
        case .pptx: kept.presentations
        case .pdf: kept.pdfs
        case .text: kept.texts
        }
    }

    func preferences(for view: CanvasItem.View) -> [String: Bool] {
        switch view {
        case .docx: ["pages": kept.documentPages, "dark": kept.darkDocuments]
        case .xlsx: ["dark": kept.darkSheets]
        case .pptx: [:]
        case .pdf: ["dark": kept.darkPdfs]
        case .text: [:]
        }
    }
}
