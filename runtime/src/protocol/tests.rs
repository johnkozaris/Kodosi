use super::Command;
use serde_json::{Value, json};

const ID: &str = "11111111-1111-4111-8111-111111111111";

#[test]
fn browser_copy_requires_an_explicit_scope() {
    let mut copy = json!({"type": "browser.copy", "requestId": ID, "name": "Firefox"});
    assert!(serde_json::from_value::<Command>(copy.clone()).is_err());
    for bad in [
        Value::Null,
        json!(""),
        json!({"site":null}),
        json!({"sites":"all"}),
    ] {
        copy["scope"] = bad;
        assert!(serde_json::from_value::<Command>(copy.clone()).is_err());
    }
    for scope in [json!({"site":"example.com"}), json!("all")] {
        copy["scope"] = scope;
        let command: Command = serde_json::from_value(copy.clone()).unwrap();
        assert_eq!(serde_json::to_value(command).unwrap(), copy);
    }
}
