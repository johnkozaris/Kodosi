use super::*;
use serde_json::json;
use uuid::Uuid;

#[test]
fn a_claim_takes_only_a_task_that_nobody_else_has() {
    let mut task: Task = serde_json::from_value(json!({
        "id":Uuid::now_v7(),"version":1,"title":"Fix the login test","description":"","closed":false,
        "assignedTo":null,"assignedName":null,"terminalId":null,"repositoryIds":[],"note":null,"issue":null
    }))
    .unwrap();
    let live = |terminal: &str| terminal == "one";
    task.claim("ana", "Ana".into(), Some("one".into()), live)
        .unwrap();
    assert_eq!(
        task.claim("ben", "Ben".into(), None, live)
            .map_err(|refusal| refusal.to_string()),
        Err("Ana has this task. Take another task, or ask them to release it.".to_owned())
    );
    assert_eq!(
        task.claim("ana", "Ana".into(), Some("two".into()), live)
            .map_err(|refusal| refusal.to_string()),
        Err("You have this task in another session. Release it there first.".to_owned())
    );
    task.claim("ana", "Ana".into(), Some("one".into()), live)
        .unwrap();
    assert_eq!(
        (task.assigned_to.as_deref(), task.terminal_id.as_deref()),
        (Some("ana"), Some("one"))
    );
    task.claim("ana", "Ana".into(), Some("two".into()), |_| false)
        .unwrap();
    assert_eq!(task.terminal_id.as_deref(), Some("two"));
    task.closed = true;
    assert!(
        task.claim("ana", "Ana".into(), Some("two".into()), live)
            .is_err()
    );
}
