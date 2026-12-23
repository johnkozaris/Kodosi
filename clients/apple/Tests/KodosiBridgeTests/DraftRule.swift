import Foundation

/// The engine's rule for unsent words in short: words come after a space, and what was sent leaves from the front.
func draftRule(_ draft: Data, _ action: Data) -> Data? {
    guard var draft = try? JSONSerialization.jsonObject(with: draft) as? [String: Any], let text = draft["text"] as? String,
          let action = try? JSONSerialization.jsonObject(with: action) as? [String: Any], let type = action["type"] as? String
    else { return nil }
    let other = (action["kept"] ?? action["draft"]) as? [String: Any]
    guard let words = (action["text"] ?? other?["text"]) as? String, !words.isEmpty else {
        return try? JSONSerialization.data(withJSONObject: draft)
    }
    let next = switch type {
    case "append": [text, words].filter { !$0.isEmpty }.joined(separator: " ")
    case "join": [words, text].filter { !$0.isEmpty }.joined(separator: " ")
    case "returned": [words, text].filter { !$0.isEmpty }.joined(separator: "\n")
    default: text.hasPrefix(words) ? String(text.dropFirst(words.count)) : text
    }
    draft["text"] = next
    draft["literal"] = next.hasPrefix("/")
    if type == "join" { draft["quote"] = draft["quote"] ?? other?["quote"] }
    return try? JSONSerialization.data(withJSONObject: draft)
}
