use serde_json::json;

use super::*;

const SETTINGS_OF_COPILOT: &str = r#"{
  "showReasoning": true,
  "model": "claude-opus-5.5",
  "footer": {
    "showQuota": false,
    "showBranch": true
  },
  "banner": "always",
  "allowedUrls": [
    "github.com"
  ]
}
"#;

struct Account {
    root: tempfile::TempDir,
    settings: PathBuf,
}

impl Account {
    fn new(settings: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let account = Self {
            settings: root.path().join(SETTINGS),
            root,
        };
        account.write(settings);
        account
    }

    fn quiet(&self) -> Arc<QuietSettings> {
        QuietSettings::load(self.root.path())
    }

    fn write(&self, text: &str) {
        std::fs::write(&self.settings, text).unwrap();
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.settings).unwrap()
    }

    fn value(&self) -> Value {
        serde_json::from_str(&self.text()).unwrap()
    }
}

async fn let_go(quiet: &Arc<QuietSettings>, terminal: Uuid) {
    let leaves = |_: &Path, terminals: &mut BTreeSet<Uuid>| terminals.remove(&terminal);
    quiet.let_go(leaves).await;
}

#[tokio::test]
async fn a_quiet_copilot_leaves_its_settings_as_they_were() {
    let account = Account::new(SETTINGS_OF_COPILOT);
    let quiet = account.quiet();
    let terminal = Uuid::now_v7();
    quiet.hold(terminal, account.settings.clone()).await;
    assert_eq!(
        account.value(),
        json!({
            "showReasoning": false,
            "model": "claude-opus-5.5",
            "footer": {"showQuota": false, "showBranch": true},
            "banner": "never",
            "allowedUrls": ["github.com"],
            "showTimestamps": false,
            "showToolDurations": false,
        })
    );
    let_go(&quiet, terminal).await;
    assert_eq!(account.text(), SETTINGS_OF_COPILOT);

    std::fs::remove_file(&account.settings).unwrap();
    quiet.hold(terminal, account.settings.clone()).await;
    assert_eq!(account.value()["banner"], "never");
    let_go(&quiet, terminal).await;
    assert!(!account.settings.exists());
}

#[tokio::test]
async fn the_last_copilot_restores_only_what_nobody_changed_in_any_order_and_after_a_restart() {
    let ids @ [a, b, c] = [Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7()];
    for [first, second, last] in [[a, b, c], [b, c, a], [c, b, a]] {
        for restart in [false, true] {
            let account = Account::new(SETTINGS_OF_COPILOT);
            let quiet = account.quiet();
            for id in ids {
                quiet.hold(id, account.settings.clone()).await;
            }
            let mut edited = account.value();
            edited["banner"] = json!("once");
            edited["footer"]["showQuota"] = json!(true);
            account.write(&edited.to_string());
            for id in [first, second] {
                let_go(&quiet, id).await;
                assert_eq!(account.value(), edited);
            }
            if restart {
                drop(quiet);
                drop(account.quiet());
            } else {
                let_go(&quiet, last).await;
            }
            let mut expected: Value = serde_json::from_str(SETTINGS_OF_COPILOT).unwrap();
            expected["banner"] = json!("once");
            expected["footer"]["showQuota"] = json!(true);
            assert_eq!(account.value(), expected);
        }
    }
}

#[tokio::test]
async fn a_copilot_that_starts_while_the_last_one_lets_go_stays_quiet() {
    let account = Account::new(SETTINGS_OF_COPILOT);
    let quiet = account.quiet();
    let terminal = Uuid::now_v7();
    quiet.hold(terminal, account.settings.clone()).await;
    let busy = lock(&quiet.writing);
    let released = quiet.let_go(|_, terminals| terminals.remove(&terminal));
    let held = quiet.hold(terminal, account.settings.clone());
    let ((), joined, ()) = tokio::join!(released, held, async { drop(busy) });
    assert!(joined);
    assert_eq!(account.value()["banner"], "never");
    let_go(&quiet, terminal).await;
    assert_eq!(account.text(), SETTINGS_OF_COPILOT);
}

#[tokio::test]
async fn settings_that_kodosi_could_not_put_back_stay_untouched() {
    let large = json!({"note": "a".repeat(MOST_BYTES - 48), "banner": "always"}).to_string();
    for settings in [
        "{\n  // Ctrl+T shows it\n  \"showReasoning\": true\n}\n",
        &large,
    ] {
        let account = Account::new(settings);
        let quiet = account.quiet();
        let terminal = Uuid::now_v7();
        quiet.hold(terminal, account.settings.clone()).await;
        assert!(account.text() == settings);
        let_go(&quiet, terminal).await;
        assert!(account.text() == settings);
    }
    let account = Account::new(SETTINGS_OF_COPILOT);
    let quiet = account.quiet();
    std::fs::create_dir(account.root.path().join(FILE)).unwrap();
    quiet.hold(Uuid::now_v7(), account.settings.clone()).await;
    assert_eq!(account.text(), SETTINGS_OF_COPILOT);
}

#[tokio::test]
async fn a_file_that_was_too_large_when_copilot_ended_is_restored_at_the_next_start() {
    let account = Account::new(SETTINGS_OF_COPILOT);
    let quiet = account.quiet();
    let terminal = Uuid::now_v7();
    quiet.hold(terminal, account.settings.clone()).await;
    let applied = account.text();
    account.write(&format!("{applied}{}", " ".repeat(MOST_BYTES)));
    let_go(&quiet, terminal).await;
    account.write(&applied);
    drop(account.quiet());
    assert_eq!(account.text(), SETTINGS_OF_COPILOT);
}

#[cfg(unix)]
#[tokio::test]
async fn a_quiet_copilot_leaves_its_folder_its_link_and_the_mode_of_its_settings() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let account = Account::new(SETTINGS_OF_COPILOT);
    let real = account.root.path().join("dotfiles-copilot");
    std::fs::create_dir(&real).unwrap();
    std::fs::rename(&account.settings, real.join(SETTINGS)).unwrap();
    let allow = |path: &Path, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    allow(&real, 0o755);
    allow(&real.join(SETTINGS), 0o644);
    let linked = account.root.path().join(".copilot");
    symlink(&real, &linked).unwrap();
    let settings = linked.join(SETTINGS);
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let quiet = account.quiet();
    let terminal = Uuid::now_v7();
    quiet.hold(terminal, settings.clone()).await;
    assert_ne!(
        std::fs::read_to_string(&settings).unwrap(),
        SETTINGS_OF_COPILOT
    );
    assert_eq!((mode(&real), mode(&settings)), (0o755, 0o644));
    assert!(linked.symlink_metadata().unwrap().is_symlink());
    let_go(&quiet, terminal).await;
    assert_eq!(
        std::fs::read_to_string(&settings).unwrap(),
        SETTINGS_OF_COPILOT
    );
    assert_eq!((mode(&real), mode(&settings)), (0o755, 0o644));
}
