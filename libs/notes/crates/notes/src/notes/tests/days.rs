use super::*;

#[test]
fn open_tasks_of_earlier_days_move_to_today_once_and_stay_with_the_task_they_belong_to() {
    for (before, yesterday, today, left, moved) in [
        (
            "[ ] Thank Leo",
            "Write up the launch\n[x] Write it\n[ ] Thank Leo",
            "",
            "Write up the launch\n[x] Write it",
            "\n[ ] Thank Leo",
        ),
        (
            "",
            "[ ] Ship Mac\n  [ ] Run tests\n[ ] Ship Android\n  [ ] Run tests",
            "",
            "",
            "\n[ ] Ship Mac\n  [ ] Run tests\n[ ] Ship Android\n  [ ] Run tests",
        ),
        (
            "",
            "[ ] A\n  [ ] Build\n    [ ] Test\n[ ] B\n  [ ] Build\n    [ ] Test",
            "Release\n[ ] A\n  [ ] Build\n[ ] B\n  [ ] Build\n    [x] Test",
            "",
            "Release\n[ ] A\n  [ ] Build\n    [ ] Test\n[ ] B\n  [ ] Build\n    [x] Test",
        ),
        // What stands in a block of code is no task, and a block without an end is none.
        (
            "",
            "```md\n```text\n[ ] Example\n  ```\n[ ] Rotate keys",
            "Notes\n```md\n[ ] Rotate keys\n```\n```unfinished\n[ ] Publish",
            "```md\n```text\n[ ] Example\n  ```",
            "Notes\n[ ] Rotate keys\n```md\n[ ] Rotate keys\n```\n```unfinished\n[ ] Publish",
        ),
    ] {
        let mut device = Device::on("2026-11-27");
        device.write("day:2026-11-26", before);
        device.write("day:2026-11-27", yesterday);
        device.write(DAY, today);
        for _ in 0..2 {
            device.restart();
            assert_eq!(device.text("day:2026-11-26"), "");
            assert_eq!(device.text("day:2026-11-27"), left);
            assert_eq!(device.text(DAY), moved);
        }
    }
}

#[test]
fn moving_tasks_keeps_archived_handwriting_on_its_line_in_both_days() {
    let mut device = Device::on("2026-11-27");
    let beside = |first, row| {
        let mut strokes = handwriting(first, 300);
        for stroke in &mut strokes {
            stroke.row = Some(row);
        }
        strokes
    };
    let yesterday = "day:2026-11-27";
    device.put(
        yesterday,
        written("[ ] Release\n  [ ] Test\nMinutes", beside(1, 2)),
    );
    device.put(DAY, written("Today\n[ ] Release\nMinutes", beside(301, 2)));
    device.restart();
    for (leaf, first, row) in [(yesterday, 1, 0), (DAY, 301, 3)] {
        let body = device.body(leaf);
        assert_eq!(body.lines()[row as usize], "Minutes");
        assert_eq!(body.ink[PAPER].strokes, beside(first, row));
    }
}

#[test]
fn a_disk_without_room_keeps_no_notebook_closed() {
    let mut device = Device::on("2026-11-27");
    device.write("day:2026-11-27", "[ ] Thank Leo");
    let blocked = device.folder.path().join("week-2026-11-23.new");
    std::fs::create_dir(&blocked).unwrap();
    assert_eq!(device.open("v", TODAY)["type"], "book");
    assert_eq!(device.text("day:2026-11-27"), "[ ] Thank Leo");
    std::fs::remove_dir(blocked).unwrap();
    device.open("v", TODAY);
    assert_eq!(device.text(DAY), "\n[ ] Thank Leo");
}

#[test]
fn a_day_that_somebody_emptied_does_not_get_its_old_words_back() {
    let mut device = Device::new();
    device.write(DAY, "Old words");
    device.restart();
    device.write(DAY, "");
    let book = device.open("v", TODAY);
    let day = &book["leaves"][0];
    assert_eq!((&day["leaf"], &day["rev"]), (&json!(DAY), &json!(2)));
}

#[test]
fn a_partial_opening_does_not_lose_the_rest_of_the_week() {
    let mut device = Device::new();
    let text = "a".repeat(220 * 1024);
    for day in 23..=28 {
        device.write(&format!("day:2026-11-{day}"), &text);
    }
    let book = device.open("v", TODAY);
    assert!(book.get("week").is_none() && book["leaves"].as_array().unwrap().len() < 6);
    let week = device.send(&json!({"type": "week", "view": "v", "monday": "2026-11-23"}));
    let leaves = week[0]["leaves"].as_array().unwrap();
    assert_eq!(leaves.len(), 6);
    assert_eq!(leaves[5]["body"]["text"], text);
}
