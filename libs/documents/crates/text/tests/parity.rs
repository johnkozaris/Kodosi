use std::{path::Path, process::Command};

use serde_json::Value;
use text::{Node, Schema, Step};

const CASES: &str = "60";

#[test]
fn each_step_gives_the_same_tree_as_prosemirror() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../views/text-parity");
    let output = Command::new("bun")
        .args(["run", "generate.ts", "1", CASES])
        .current_dir(folder)
        .output()
        .expect("bun runs at test time");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut steps = 0;
    let mut mark_sets = 0;
    let mut schema = None;
    for (line, text) in String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .enumerate()
    {
        let case: Value = serde_json::from_str(text).unwrap();
        if case.get("nodes").is_some() {
            schema = Some(Schema::built_in(text));
            continue;
        }
        let schema = schema.as_ref().unwrap();
        let mut doc = Node::from_json(schema, &case["doc"]).unwrap();
        assert_eq!(doc.to_json(schema), case["doc"], "line {line}");
        for (index, entry) in case["steps"].as_array().unwrap().iter().enumerate() {
            let step = Step::from_json(schema, &entry["step"]).unwrap();
            mark_sets += usize::from(matches!(step, Step::MarkSet { .. }));
            assert_eq!(
                step.to_json(schema),
                entry["step"],
                "line {line}, step {index}"
            );
            let after = step.apply(schema, &doc).ok();
            assert_eq!(
                after
                    .as_ref()
                    .map_or(Value::Null, |node| node.to_json(schema)),
                entry["after"],
                "line {line}, step {index}: {}",
                entry["step"]
            );
            doc = after.unwrap_or(doc);
            steps += 1;
        }
    }
    assert!(steps > 1000, "only {steps} steps ran");
    assert!(mark_sets > 100, "only {mark_sets} markSet steps ran");
}
