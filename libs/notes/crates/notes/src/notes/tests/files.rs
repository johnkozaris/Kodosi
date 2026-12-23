use super::*;
use crate::contract::MOST_FILE_BYTES;

const LEAF: &str = "page:ideas";
const TEXT: &str = "Before\n![](file:paper)\nAfter";

/// Puts an attachment on the page, with the bytes that the view has of it.
fn attach(device: &mut Device, size: usize, bytes: &Value) -> Value {
    let marks = json!({
        "height": 600, "insert": [[0, {"id": 7, "width": 3, "subunits": 64, "points": [12801, 25604, 128]}]]
    });
    let shown = json!({
        "text": whole(&device.text(LEAF), TEXT)["text"],
        "files": {"paper": {"name": "practice.svg", "mime": "image/svg+xml", "size": size}},
        "ink": {"file:paper": marks}
    });
    let mut edit = device.edit("v", LEAF, &shown);
    edit["bytes"] = bytes.clone();
    device.send(&edit).swap_remove(0)
}

fn detach(device: &mut Device) {
    let hidden = json!({
        "text": whole(TEXT, "")["text"], "files": {"paper": null}, "ink": {"file:paper": null}
    });
    let edit = device.edit("v", LEAF, &hidden);
    assert_eq!(device.send(&edit)[0]["type"], "saved");
}

fn bytes(device: &mut Device) -> Value {
    let get = json!({"type": "getFile", "view": "v", "id": "paper"});
    device.send(&get).swap_remove(0)["data"].take()
}

#[test]
fn an_attachment_goes_with_its_line_and_comes_back_only_with_its_bytes() {
    let mut device = Device::new();
    let paper = json!({"paper": "PHN2Zy8+"});
    assert_eq!(attach(&mut device, 6, &paper)["lost"], false);
    let before = device.body(LEAF);
    detach(&mut device);
    assert_eq!(bytes(&mut device), "");

    // The words stay when the attachment cannot. What is not whole is no attachment.
    let groups = MOST_FILE_BYTES / 3 + 1;
    let long = "AAAA".repeat(groups);
    for (size, bytes) in [
        (6, json!({})),
        (2, json!({"paper": "YQ=="})),
        (1, json!({"paper": "YR=="})),
        (1, json!({"paper": "===="})),
        (groups * 3, json!({"paper": long})),
    ] {
        let answer = attach(&mut device, size, &bytes);
        assert_eq!(
            (&answer["type"], &answer["lost"], &answer["body"]),
            (
                &json!("saved"),
                &json!(true),
                &json!({"text": "Before\nAfter", "ink": {}, "files": {}})
            )
        );
        device.write(LEAF, "");
    }

    // A view that undoes brings the bytes along, and they are on every device.
    assert_eq!(attach(&mut device, 6, &paper)["lost"], false);
    device.restart();
    let mut phone = Device::new();
    Server::default().trade(&mut device, &mut phone);
    for device in [&mut device, &mut phone] {
        assert_eq!(device.body(LEAF), before);
        assert_eq!(bytes(device), "PHN2Zy8+");
    }

    let far = json!({
        "text": {"at": 0, "remove": 0, "insert": "![](file:far)\n"},
        "files": {"far": {"name": "big.bin", "mime": "application/octet-stream", "size": 99_999, "localPath": "/big.bin"}}
    });
    let edit = device.edit("v", LEAF, &far);
    assert_eq!(device.send(&edit)[0]["lost"], false);
    assert_eq!(device.body(LEAF).files.len(), 2);
}

#[test]
fn an_attachment_that_no_page_took_does_not_travel() {
    let mut device = Device::new();
    let paper = json!({"paper": "PHN2Zy8+"});
    let mut long = device.edit("v", LEAF, &whole("", &lines(1, 4000)));
    long["change"]["files"] =
        json!({"paper": {"name": "practice.svg", "mime": "image/svg+xml", "size": 6}});
    long["bytes"] = paper.clone();
    assert_eq!(device.send(&long)[0]["full"], true);
    assert!(device.notes.push().unwrap().is_none());

    // The disk took the attachment and then not the page.
    let blocked = device.folder.path().join("page-ideas.new");
    std::fs::create_dir(&blocked).unwrap();
    let mut edit = device.edit("v", LEAF, &whole("", TEXT));
    edit["change"]["files"] = long["change"]["files"].clone();
    edit["bytes"] = paper;
    assert!(device.notes.frame(&edit.to_string()).is_err());
    std::fs::remove_dir(blocked).unwrap();
    device.restart();
    assert!(device.notes.push().unwrap().is_none());
}
