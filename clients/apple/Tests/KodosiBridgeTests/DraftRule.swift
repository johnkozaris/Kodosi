import Foundation

/// A stand-in for the engine's rule for unsent words, because these tests run without the engine. It is not the
/// rule. It puts the pieces in their order with a mark between them and takes sent words from the front. How words
/// really join is the engine's to say, and the engine's own tests say it, so no test here can depend on it.
func draftRule(_ draft: Data, _ action: Data) -> Data? {
    guard var draft = try? JSONSerialization.jsonObject(with: draft) as? [String: Any], let text = draft["text"] as? String,
          let action = try? JSONSerialization.jsonObject(with: action) as? [String: Any], let type = action["type"] as? String
    else { return nil }
    let other = (action["kept"] ?? action["draft"]) as? [String: Any]
    guard let words = (action["text"] ?? other?["text"]) as? String, !words.isEmpty else {
        return try? JSONSerialization.data(withJSONObject: draft)
    }
    let next = switch type {
    case "append", "line": pieces(text, words)
    case "join", "returned": pieces(words, text)
    default: text.hasPrefix(words) ? String(text.dropFirst(words.count)) : text
    }
    draft["text"] = next
    draft["literal"] = next.hasPrefix("/")
    if type == "join" { draft["quote"] = draft["quote"] ?? other?["quote"] }
    return try? JSONSerialization.data(withJSONObject: draft)
}

/// Words in their order, as the stand-in leaves them in a draft.
func pieces(_ words: String...) -> String {
    words.filter { !$0.isEmpty }.joined(separator: "|")
}
