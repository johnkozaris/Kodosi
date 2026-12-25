//! The commands for the account, and what a person reads about the sign-in.

use serde_json::json;

use super::{
    arguments::AuthAction,
    link::{Cli, Context, said},
};
use crate::{
    Result,
    identity::storage::CredentialStore,
    protocol::{AccountState, AccountStep, Waits},
};

pub(super) async fn run(action: &AuthAction, cli: &mut Cli) -> Result<()> {
    match action {
        AuthAction::Login => {
            let command = json!({"type":"auth.login.start"});
            cli.run(command, |_, context| shown(context)).await
        }
        AuthAction::Logout => {
            let command = json!({"type":"auth.logout"});
            cli.run(command, said("Signed out.")).await
        }
        AuthAction::DeleteAccount => {
            let command = json!({"type":"auth.deleteAccount"});
            cli.run(command, said("The account is deleted.")).await
        }
    }
}

/// The sign-in of this device, as the host said last.
pub(super) fn account(context: &Context) -> AccountState {
    serde_json::from_value(context.latest("account.state").clone()).unwrap_or_default()
}

/// What a person has to do first when this device is not approved.
pub(super) fn unapproved(context: &Context) -> Option<String> {
    let signed_in = account(context).device_id.is_some();
    (signed_in && account(context).step != AccountStep::Ready).then(|| shown(context))
}

pub(super) fn shown(context: &Context) -> String {
    let account = account(context);
    let said = account.message.as_ref().map(ToString::to_string);
    if account.device_id.is_none() || account.step == AccountStep::Restoring {
        let nobody = "Not signed in. Sessions on this computer work without an account.\nSign in to use them from your other devices and to share them: kodosi auth login";
        return match (account.step, said) {
            (AccountStep::Restoring, said) => closed_keychain(&account)
                .or(said)
                .unwrap_or_else(|| "Kodosi signs you in.".to_owned()),
            (_, Some(said)) => format!("{said}\n{nobody}"),
            (_, None) => nobody.to_owned(),
        };
    }
    let name = account.display_name.as_deref().unwrap_or_default();
    let mut lines = vec![if name.is_empty() {
        "Signed in.".to_owned()
    } else {
        format!("Signed in as {name}.")
    }];
    lines.extend(kept(&account));
    lines.extend(untrusted(&account));
    lines.join("\n")
}

/// A keychain that holds the sign-in and does not open. At a prompt, often over ssh, no new try opens it, so the
/// person hears what does.
fn closed_keychain(account: &AccountState) -> Option<String> {
    let closed = account.waits_for == Some(Waits::Keys)
        && account.credential_store == Some(CredentialStore::Keychain);
    let keychain = if cfg!(target_os = "linux") {
        "keychain"
    } else {
        "Keychain"
    };
    closed.then(|| {
        format!(
            "Kodosi cannot open the {keychain}, where it keeps your sign-in.\nUnlock the {keychain}, or open Kodosi in your desktop session."
        )
    })
}

/// Why this device is not approved, and how it gets there.
pub(super) fn untrusted(account: &AccountState) -> Option<String> {
    if account.step == AccountStep::Ready {
        return None;
    }
    let said = account.message.as_ref().map(ToString::to_string);
    Some(format!(
        "This device is not approved. {}Run `kodosi devices link`, `kodosi devices recover`, or `kodosi devices reset` to start fresh.",
        said.map(|said| format!("{said}\n")).unwrap_or_default()
    ))
}

fn kept(account: &AccountState) -> Option<String> {
    let folder = account.credential_folder.as_deref().unwrap_or_default();
    Some(match account.credential_store? {
        CredentialStore::Keychain if cfg!(target_os = "linux") => {
            "Kodosi keeps your sign-in in the keychain (Secret Service).".to_owned()
        }
        CredentialStore::Keychain => "Kodosi keeps your sign-in in the Keychain.".to_owned(),
        CredentialStore::ProtectedFile => format!(
            "Kodosi keeps your sign-in in files that Windows protects for you, in {folder}."
        ),
        CredentialStore::PrivateFile => {
            format!("Kodosi keeps your sign-in in private files in {folder}.")
        }
    })
}
