use std::path::PathBuf;

use base64::Engine as _;

use super::{
    Canvas, CanvasAnswer, CanvasHandle, CanvasOpen, CanvasRequest, PART_BYTES, browser_agent,
    files::{Files, Showing, Stamp, examine_all},
};
use crate::text::Text;

async fn show(files: &mut Files, paths: Vec<PathBuf>, stamp: &Stamp) -> Result<Showing, Text> {
    Ok(files.show(examine_all(paths).await?, stamp).await)
}

#[test]
fn parts_preserve_the_received_prefix_and_obey_both_decoded_size_limits() {
    let standard = base64::engine::general_purpose::STANDARD;
    let mut bytes = vec![3; 9];
    let limit = bytes.len() + PART_BYTES;
    let part = vec![7; PART_BYTES];
    for data in [
        standard.encode(vec![8; PART_BYTES + 1]),
        standard.encode(vec![8; PART_BYTES + 2]),
        standard.encode(vec![8; PART_BYTES + 3]),
        "ZGF0YQ=!".to_owned(),
    ] {
        assert!(super::append_part(&data, &mut bytes, limit + 4).is_err());
        assert_eq!(bytes, [3; 9]);
    }
    let encoded = standard.encode(&part);
    assert!(super::append_part(&encoded, &mut bytes, limit - 1).is_err());
    assert_eq!(bytes, [3; 9]);
    super::append_part(&encoded, &mut bytes, limit).unwrap();
    assert_eq!(&bytes[9..], part);
    assert!(super::append_part("YQ==", &mut bytes, limit).is_err());
    assert_eq!(bytes.len(), limit);
}

#[test]
fn remote_file_keys_obey_the_same_byte_limit_in_requests_and_snapshots() {
    let longest = format!("{}📂", "a".repeat(super::MOST_KEY - 4));
    for (key, valid) in [
        (longest.clone(), true),
        (format!("a{longest}"), false),
        ("a\0".to_owned(), false),
    ] {
        let mark = Some(CanvasOpen {
            key: key.clone(),
            at: 1,
        });
        for (open, change) in [(mark.clone(), None), (None, mark)] {
            let canvas = Canvas {
                open,
                change,
                ..Canvas::default()
            };
            assert_eq!(canvas.is_valid(), valid);
        }
        for request in [
            CanvasRequest::Read {
                preview: false,
                key: key.clone(),
                revision: 1,
                offset: 0,
            },
            CanvasRequest::Trash { key: key.clone() },
            CanvasRequest::Remove {
                keys: vec!["/a/plan.md".into(), key],
            },
        ] {
            assert_eq!(request.is_valid(), valid);
        }
    }
}

fn canvas(folder: &std::path::Path) -> CanvasHandle {
    let services = super::CanvasServices::new(folder, true, tokio::sync::watch::channel(None).1);
    CanvasHandle::spawn(uuid::Uuid::now_v7(), folder, services)
}

#[tokio::test]
async fn a_person_adds_a_file_and_a_taken_name_gets_a_number() {
    let folder = tempfile::tempdir().unwrap();
    let canvas = canvas(folder.path());
    canvas.moved_to(folder.path().to_owned());
    for (number, words) in [
        ("notes.md", b"first".as_slice()),
        ("notes 2.md", b"second".as_slice()),
    ] {
        let file =
            crate::terminal::SentFile::new(bytes::Bytes::from_static(words), "notes.md".to_owned())
                .unwrap();
        let key = canvas.attach(file, false).await.unwrap();
        assert!(key.ends_with(number), "{key}");
        assert_eq!(std::fs::read(folder.path().join(number)).unwrap(), words);
    }
    let first = std::fs::read(folder.path().join("notes.md")).unwrap();
    assert_eq!(first, b"first");
    assert_eq!(canvas.current().unwrap().items.len(), 2);
}

#[tokio::test]
async fn the_browser_of_a_session_that_becomes_shared_says_it_keeps_its_own_sign_ins() {
    let folder = tempfile::tempdir().unwrap();
    let canvas = canvas(folder.path());
    let saved = super::SavedCanvas {
        browser: Some("https://example.com".to_owned()),
        ..Default::default()
    };
    canvas.restore(saved.clone(), uuid::Uuid::now_v7());
    assert_eq!(canvas.saved(), saved);
    let mut state = canvas.state();
    let own = |canvas: &Canvas| canvas.browser.as_ref().map(|browser| browser.own_sign_ins);
    state
        .wait_for(|canvas| own(canvas) == Some(false))
        .await
        .unwrap();

    for shared in [true, false] {
        canvas.set_shared(shared);
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            state.wait_for(|canvas| own(canvas) == Some(shared)),
        )
        .await
        .expect("the browser's sign-in profile follows the session")
        .unwrap();
    }
}

#[tokio::test]
async fn interleaving_files_cannot_splice_different_versions_of_one_page() {
    let folder = tempfile::tempdir().unwrap();
    let page = folder.path().join("report.html");
    let other = folder.path().join("other.html");
    std::fs::write(&page, vec![b'a'; PART_BYTES + 1]).unwrap();
    std::fs::write(&other, b"other").unwrap();
    let stamp = Stamp::default();
    let mut files = Files::new(folder.path());
    show(&mut files, vec![page.clone(), other], &stamp)
        .await
        .unwrap();
    let items = files.items();
    let (a, b) = (&items[1], &items[0]);
    let read = async |files: &mut Files, item: &super::CanvasItem, offset| {
        files
            .read(&item.key, item.revision, offset, false, &stamp)
            .await
            .unwrap()
    };
    assert!(matches!(
        read(&mut files, a, 0).await,
        CanvasAnswer::Part { .. }
    ));
    read(&mut files, b, 0).await;
    assert!(matches!(
        read(&mut files, a, PART_BYTES as u64).await,
        CanvasAnswer::Part { .. }
    ));
    read(&mut files, b, 0).await;
    std::fs::write(page, vec![b'b'; PART_BYTES + 2]).unwrap();
    let CanvasAnswer::Stale { revision, .. } = read(&mut files, a, PART_BYTES as u64).await else {
        panic!("an edited page needs a fresh read");
    };
    assert!(revision > a.revision);
    let current = &files.items()[1];
    assert_eq!(current.revision, revision);
    assert_eq!(current.bytes, (PART_BYTES + 2) as u64);
    assert!(files.check(&stamp).await.changed.is_empty());
    let CanvasAnswer::Part { data, .. } = read(&mut files, current, 0).await else {
        panic!("expected the new page");
    };
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .unwrap(),
        vec![b'b'; PART_BYTES]
    );
}

#[tokio::test]
async fn a_restored_canvas_recovers_the_latest_temporary_html_until_the_original_returns() {
    let folder = tempfile::tempdir().unwrap();
    let page = folder.path().join("report.html");
    let other = folder.path().join("old.html");
    std::fs::write(&other, b"older").unwrap();
    std::fs::write(&page, b"first").unwrap();
    let stamp = Stamp::default();
    let mut files = Files::new(folder.path());
    show(&mut files, vec![other, page.clone()], &stamp)
        .await
        .unwrap();
    std::fs::write(&page, b"edited").unwrap();
    files.check(&stamp).await;
    let (paths, preferred) = files.saved();
    drop(files);
    std::fs::remove_file(&page).unwrap();

    let stamp = Stamp::default();
    let mut restored = Files::new(folder.path());
    restored.restore(paths.clone(), preferred, &stamp).await;
    let read = async |files: &mut Files, item: &super::CanvasItem| {
        let CanvasAnswer::Part { data, .. } = files
            .read(&item.key, item.revision, 0, false, &stamp)
            .await
            .unwrap()
        else {
            panic!("expected the page");
        };
        super::BASE64.decode(data).unwrap()
    };
    let item = restored
        .items()
        .into_iter()
        .max_by_key(|item| item.changed)
        .unwrap();
    assert_eq!(item.name, "report.html");
    assert_eq!(item.key, paths[0]);
    assert_eq!(
        std::fs::read(item.recovered_path.as_ref().unwrap()).unwrap(),
        b"edited"
    );
    assert_eq!(restored.saved().0, paths);
    assert_eq!(read(&mut restored, &item).await, b"edited");
    assert!(!page.exists());
    std::fs::write(&page, b"newest").unwrap();
    let changed = restored.check(&stamp).await;
    let current = &restored.items()[0];
    assert_eq!(changed.changed, [item.key]);
    assert!(current.recovered_path.is_none());
    assert!(current.revision > item.revision);
    assert_eq!(read(&mut restored, current).await, b"newest");
}

#[tokio::test]
async fn a_temporary_page_belongs_only_to_the_canvas_that_kept_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("report.html");
    let first = folder.path().join("first");
    let second = folder.path().join("second");
    let stamp = Stamp::default();
    let mut files = Files::new(&first);
    std::fs::write(&path, b"private").unwrap();
    show(&mut files, vec![path.clone()], &stamp).await.unwrap();
    let key = files.items()[0].key.clone();
    std::fs::remove_file(&path).unwrap();
    let mut other = Files::new(&second);
    other.restore(vec![key.clone()], None, &stamp).await;
    assert!(other.items()[0].missing);

    files.remove(std::slice::from_ref(&key)).await;
    let mut restored = Files::new(&first);
    restored.restore(vec![key], None, &stamp).await;
    assert!(restored.items()[0].missing);
}

#[test]
fn the_browser_keeps_its_session_and_hides_what_an_agent_types() {
    use browser_agent::BrowserCommand;
    let argv = |words: &str| {
        let words = words.split_whitespace().map(ToOwned::to_owned);
        words.collect::<Vec<_>>()
    };
    let refused = |words: &str| BrowserCommand::parse(&argv(words)).refused().is_some();
    for flag in [
        "--session",
        "--profile",
        "-p",
        "--restore",
        "--engine",
        "--cdp",
    ] {
        let joined = format!("{flag}=x");
        let measured = browser_agent::box_arguments(&joined);
        assert!(BrowserCommand::parse(&measured).refused().is_none());
        assert_eq!(measured.last().unwrap().trim_start(), joined);
        for arguments in [
            format!("{flag} x open"),
            format!("open {flag} x"),
            format!("{joined} open"),
            format!("open {joined}"),
        ] {
            assert!(refused(&arguments), "{arguments}");
        }
    }
    for arguments in [
        "-px open",
        "connect 9222",
        "--cdp=9222 --help",
        "close --all",
        "--timeout 1000 close -a",
        "--quiet true close --all",
        "--smooth-scrolling true connect 9222",
        "--observe plugins add some-plugin",
        "--capture example connect 9222",
    ] {
        assert!(refused(arguments), "{arguments}");
    }
    for arguments in [
        "open https://example.com",
        "snapshot -i --json",
        "--observe click @e3",
        "fill @e3 --all",
        "fill @e3 install",
        "close",
    ] {
        assert!(!refused(arguments), "{arguments}");
    }
    for (arguments, shown) in [
        (
            "--headers {\"a\":\"Bearer\"} open https://example.com",
            "open https://example.com",
        ),
        (
            "open https://user:pass@example.com/token?code=secret#key",
            "open https://example.com",
        ),
        ("--observe true fill @e3 secret", "fill"),
        ("--timeout 5000 type @e3 secret", "type"),
        ("eval secret", "eval"),
        ("cookies set secret", "cookies"),
        ("click [value=private]", "click"),
        ("--json false click --button left -- @e2", "click @e2"),
        ("--json", ""),
    ] {
        assert_eq!(BrowserCommand::parse(&argv(arguments)).words(), shown);
    }
}
