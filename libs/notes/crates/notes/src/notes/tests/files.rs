use super::*;
use crate::contract::MOST_FILE_BYTES;

fn upload(size: usize, data: &str) -> Value {
    json!({
        "type": "putFile", "view": "v", "id": "paper", "name": "practice.svg", "mime": "image/svg+xml", "size": size, "data": data
    })
}

fn bytes(device: &mut Device) -> Value {
    let get = json!({"type": "getFile", "view": "v", "id": "paper"});
    device.send(&get).swap_remove(0)["data"].take()
}

#[test]
fn a_malformed_replacement_cannot_change_the_attachment_that_syncs() {
    let (mut mac, mut phone) = (Device::new(), Device::new());
    let mut put = |size, data: &str| mac.send(&upload(size, data))[0]["ok"] == true;
    assert!(put(11, "aGVsbG8gd29ybGQ="));
    assert!(!put(2, "YQ==")); // Same encoded length, different decoded length.
    assert!(!put(1, "YR=="));
    assert!(!put(1, "===="));
    let groups = MOST_FILE_BYTES / 3 + 1;
    assert!(!put(groups * 3, &"AAAA".repeat(groups)));
    Server::default().trade(&mut mac, &mut phone);
    assert_eq!(bytes(&mut phone), "aGVsbG8gd29ybGQ=");
}

#[test]
fn an_attachment_goes_with_its_line_and_comes_back_only_with_its_bytes() {
    let mut device = Device::new();
    let leaf = "page:ideas";
    let text = "Before\n![](file:paper)\nAfter";
    let marks = json!({
        "height": 600, "insert": [[0, {"id": 7, "width": 3, "subunits": 64, "points": [12801, 25604, 128]}]]
    });
    let shown = json!({
        "text": {"at": 0, "remove": 0, "insert": text},
        "files": {"paper": {"name": "practice.svg", "mime": "image/svg+xml", "size": 6}},
        "ink": {"file:paper": marks}
    });
    let hidden = json!({
        "text": {"at": 0, "remove": text.len(), "insert": ""}, "files": {"paper": null}, "ink": {"file:paper": null}
    });
    let change = |device: &mut Device, change: &Value| {
        let edit = device.edit("v", leaf, change);
        device.send(&edit).swap_remove(0)
    };
    device.send(&upload(6, "PHN2Zy8+"));
    device.notes.push().unwrap().unwrap();
    device.notes.pushed(1).unwrap();
    assert_eq!(change(&mut device, &shown)["lost"], false);
    let before = device.body(leaf);
    change(&mut device, &hidden);
    assert_eq!(bytes(&mut device), "");

    // The words stay when the attachment cannot.
    let answer = change(&mut device, &shown);
    assert_eq!(
        (&answer["type"], &answer["lost"]),
        (&json!("saved"), &json!(true))
    );
    assert_eq!(
        answer["body"],
        json!({"text": "Before\nAfter", "ink": {}, "files": {}})
    );
    change(&mut device, &whole("Before\nAfter", ""));

    // A view that undoes brings the bytes along.
    device.send(&upload(6, "PHN2Zy8+"));
    assert_eq!(change(&mut device, &shown)["lost"], false);
    device.restart();
    assert_eq!(device.body(leaf), before);
    assert_eq!(bytes(&mut device), "PHN2Zy8+");

    let far = json!({
        "text": {"at": 0, "remove": 0, "insert": "![](file:far)\n"},
        "files": {"far": {"name": "big.bin", "mime": "application/octet-stream", "size": 99_999, "localPath": "/big.bin"}}
    });
    assert_eq!(change(&mut device, &far)["lost"], false);
    assert_eq!(device.body(leaf).files.len(), 2);
}

#[test]
fn an_attachment_that_no_page_took_does_not_travel() {
    let mut device = Device::new();
    device.send(&upload(6, "PHN2Zy8+"));
    device.send(&json!({"type": "dropFile", "id": "paper"}));
    assert!(device.notes.push().unwrap().is_none());
}
