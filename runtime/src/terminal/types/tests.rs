use super::{Checkpoint, TERMINAL_SNAPSHOT_MAX_BYTES, TerminalCheckpointError, TerminalMetadata};
use ghostty_vt::{Terminal, TerminalPolicy};

fn in_folder(directory: &str) -> TerminalMetadata {
    TerminalMetadata {
        directory: Some(directory.to_owned()),
        ..TerminalMetadata::default()
    }
}

proptest::proptest! {
    #[test]
    fn a_control_character_invalidates_both_reported_paths(
        folder in "[a-zA-Zα-ω一-丑]{1,25}", control in "\\p{Cc}",
    ) {
        for root in ["/", "C:/", r"D:\", r"\\server\share\"] {
            let valid = format!("{root}{folder}");
            let invalid = format!("{valid}{control}tail");
            assert!(in_folder(&valid).is_valid());
            assert!(!in_folder(&invalid).is_valid());
            assert!(!TerminalMetadata { repository_dir: Some(invalid), ..in_folder(&valid) }.is_valid());
        }
    }
}

#[test]
fn a_snapshot_over_the_size_limits_or_unreadable_is_refused_before_it_decodes() {
    let mut wide = Terminal::new(1025, 4, TerminalPolicy::default()).expect("terminal");
    let snapshot = wide
        .snapshot(crate::terminal::snapshot_limits(u64::MAX))
        .expect("snapshot");

    assert!(matches!(
        Checkpoint::new(snapshot, false),
        Err(TerminalCheckpointError::InvalidSize(_))
    ));
    for unreadable in [&b""[..], b"GHOSTSNP\x01\x00", b"not a snapshot"] {
        assert_eq!(
            Checkpoint::new(unreadable.to_vec(), false),
            Err(TerminalCheckpointError::UnreadableSnapshot)
        );
    }
    assert_eq!(
        Checkpoint::new(vec![0; TERMINAL_SNAPSHOT_MAX_BYTES + 1], false),
        Err(TerminalCheckpointError::SnapshotTooLarge {
            actual: TERMINAL_SNAPSHOT_MAX_BYTES + 1,
            maximum: TERMINAL_SNAPSHOT_MAX_BYTES,
        })
    );
}
