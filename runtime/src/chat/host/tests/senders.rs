//! No agent keeps in its record who wrote a message. The chat says it after a new start too.

use super::{super::senders::Senders, *};
use crate::chat::items::ChatPerson;

/// What stands in the chat as words of a person, and who wrote it.
fn written(play: &Play) -> Vec<(&str, Option<&ChatPerson>)> {
    let items = play.view.items.iter();
    let words = items.filter_map(|item| match &item.body {
        ChatBody::Person { text, by, .. } => Some((text.as_str(), by.as_ref())),
        _ => None,
    });
    words.collect()
}

/// Sam is a visitor of this session.
#[tokio::test]
async fn words_of_a_visitor_and_of_the_owner_keep_their_names_when_a_new_start_reads_the_record() {
    let root = tempfile::tempdir().unwrap();
    for name in ["claude", "copilot", "codex"] {
        let senders = Arc::new(Senders::load(root.path()));
        let mut play = Play::among(name, Arc::clone(&senders));
        let (visitor, owner) = (format!("{name} of Sam"), format!("{name} of the owner"));
        for (words, by) in [(&visitor, Some(sam())), (&owner, None)] {
            play.writes_as(by, words, false);
            play.reads(words);
            play.rests();
        }
        let sam = sam();
        let expected = [(visitor.as_str(), Some(&sam)), (owner.as_str(), None)];
        assert_eq!(written(&play), expected, "{name}");
        senders.saved().await;

        let mut later = Play::among(name, Arc::new(Senders::load(root.path())));
        later.recalls(&play, &[&visitor, &owner]);
        assert_eq!(written(&later), expected, "{name} after a new start");
    }
}

#[tokio::test]
async fn a_no_of_a_visitor_with_words_keeps_its_name_too() {
    let senders = Arc::new(Senders::default());
    for (name, asks, record) in [
        (
            "claude",
            vec![
                json!({"k":"row","door":"response","content":[
                    {"type":"tool_use","id":"claude","name":"Write","input":{"file_path":"a"}}]}),
                json!({"k":"ask","ask":"a","call":"claude","tool":"Write","input":{"file_path":"a"}}),
            ],
            json!({"k":"row","door":"tool-result","content":[
                {"type":"tool_result","tool_use_id":"claude","is_error":true,"content":[{"type":"text",
                "text":"The user doesn't want to proceed with this tool use. The tool use was \
                    rejected (eg. if it was a file edit, the new_string was NOT written to the \
                    file). To tell you how to proceed, the user said:\nCall it b"}]}]}),
        ),
        (
            "copilot",
            vec![
                json!({"k":"event","type":"tool.execution_start","data":{
                    "toolCallId":"copilot","toolName":"bash","arguments":{"command":"ls"}}}),
                json!({"k":"ask","ask":"a","request":{"kind":"shell","toolCallId":"copilot",
                    "commands":[{"identifier":"ls"}]}}),
            ],
            json!({"k":"history","events":[{"type":"permission.completed","data":{
                "toolCallId":"copilot","result":{"feedback":"Call it b"}}}]}),
        ),
    ] {
        let mut play = Play::among(name, Arc::clone(&senders));
        let mut later = Play::among(name, Arc::clone(&senders));
        later.take(asks[0].clone());
        for event in asks {
            play.take(event);
        }
        let text = Some("Call it b".to_owned());
        play.answer(&ChatAnswer::Deny { text }).unwrap();
        later.take(record);
        let sam = sam();
        for play in [&play, &later] {
            assert_eq!(written(play), [("Call it b", Some(&sam))], "{name}");
        }
    }
}
