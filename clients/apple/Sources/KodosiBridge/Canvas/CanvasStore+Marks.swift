import Foundation

/// What a person asks about the marks on a thing, as the page of the marks hands it over.
public struct MarksQuestion: Decodable, Sendable {
    let text: String
    let pictures: [Data]
    let strokes: [UInt64]
    let sheet: String?
    let address: String?
}

public extension CanvasStore {
    /// The way to the others who draw on this thing.
    func marks(on key: String, in session: String) -> PipeLink {
        links.link(to: "sheet:\(key)", of: session)
    }

    /// What the person wrote about the marks on a thing and did not send.
    func unsentWords(about key: String, in session: String) -> UnsentWords {
        let words = UnsentWords(commands: commands)
        words.open(.marks(session: session, key: key))
        return words
    }

    /// Gives what people marked to who works there: the agent of the session, or Dosi. Says whether they have it.
    func ask(_ question: MarksQuestion, about thing: CanvasShown, in session: RuntimeSession) async -> Bool {
        do {
            var pictures: [Data] = []
            for picture in question.pictures {
                guard let ready = await AgentPicture.ready(picture) else { throw CanvasError.unreadable }
                pictures.append(ready)
            }
            try await AgentPicture.withFiles(pictures) { [commands] files in
                _ = try await commands.request("canvas.mark", [
                    "sessionId": .string(session.id), "expectedRuntimeIncarnationId": .string(session.incarnationId),
                    "key": .string(thing.key), "pictures": .strings(files.map(\.path)), "address": question.address.map(JSONValue.string),
                    "strokes": .array(question.strokes.map(JSONValue.uint)), "sheet": question.sheet.map(JSONValue.string),
                    "text": .string(question.text),
                ])
            }
            return true
        } catch {
            commands.report(error)
            return false
        }
    }
}
