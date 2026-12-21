#[cfg(feature = "host")]
use std::{
    ffi::OsStr,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{Error, Result};

#[cfg(feature = "host")]
use crate::git::run as git;

#[cfg(feature = "host")]
mod changes;

#[cfg(feature = "host")]
const REMOVAL_LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeChanges {
    pub added: u32,
    pub removed: u32,
}

#[cfg(feature = "host")]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Worktree {
    pub path: PathBuf,
    repository: PathBuf,
    branch: String,
    base: String,
}

#[cfg(feature = "host")]
pub(crate) fn repository(directory: &Path) -> Option<&Path> {
    directory
        .ancestors()
        .find(|folder| folder.join(".git").exists())
}

#[cfg(feature = "host")]
pub(crate) fn main_repository(directory: &Path) -> Option<PathBuf> {
    let found = repository(directory)?;
    let root = kodosi_os::fs::canonicalize(found).ok()?;
    let dot_git = root.join(".git");
    let metadata = std::fs::metadata(&dot_git).ok()?;
    let resolved = if metadata.is_dir() {
        root
    } else if metadata.is_file()
        && let Some(main) = linked_main_repository(&root, &dot_git)
    {
        main
    } else {
        root
    };
    crate::terminal::is_valid_folder(&resolved.to_string_lossy()).then_some(resolved)
}

#[cfg(feature = "host")]
fn linked_main_repository(root: &Path, dot_git: &Path) -> Option<PathBuf> {
    let content = read_small_text(dot_git)?;
    let raw_gitdir = content.trim().strip_prefix("gitdir:")?.trim();
    if raw_gitdir.is_empty() {
        return None;
    }
    let gitdir = kodosi_os::fs::canonicalize(&root.join(raw_gitdir)).ok()?;
    if !gitdir.is_dir() {
        return None;
    }
    let common_raw = read_small_text(&gitdir.join("commondir"))?;
    let common_raw = common_raw.trim();
    if common_raw.is_empty() {
        return None;
    }
    let common = kodosi_os::fs::canonicalize(&gitdir.join(common_raw)).ok()?;
    if !common.is_dir() || common.file_name() != Some(OsStr::new(".git")) {
        return None;
    }
    let parent = common.parent()?.to_path_buf();
    parent.is_dir().then_some(parent)
}

#[cfg(feature = "host")]
fn read_small_text(path: &Path) -> Option<String> {
    // Refuse FIFOs/devices so an untrusted .git or commondir path can never block a worker thread.
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(4096).read_to_end(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

pub(crate) fn check_branch_text(name: &str) -> Result<()> {
    let plain = !name.is_empty()
        && name.len() <= 100
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'/'))
        && !name.starts_with(['-', '/', '.'])
        && !name.ends_with(['/', '.'])
        && !name.contains("..")
        && !name.contains("//");
    plain.ok_or_else(|| {
        Error::Refused(text!(
            "Use letters, numbers, dots, dashes and slashes in a branch name."
        ))
    })
}

#[cfg(feature = "host")]
pub(crate) async fn create(
    directory: &Path,
    branch: &str,
    place: Option<&Path>,
) -> Result<Worktree> {
    check_branch_text(branch)?;
    git(directory, &["check-ref-format", "--branch", branch]).await?;
    let folder = git(directory, &["rev-parse", "--show-toplevel"])
        .await
        .map(PathBuf::from)
        .map_err(|_| Error::Refused(text!("This folder is not in a Git repository.")))?;
    let base = git(&folder, &["rev-parse", "--verify", "HEAD"])
        .await
        .map_err(|_| Error::Refused(text!("Make a first commit before you start a branch.")))?;
    let repository = main_folder(&folder).await.unwrap_or_else(|| folder.clone());
    let name = repository
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| Error::Refused(text!("The repository folder has no name.")))?;
    let name = format!("{name}-{}", branch.replace('/', "-"));
    let path = place
        .or_else(|| repository.parent())
        .ok_or_else(|| Error::Refused(text!("The repository has no folder beside it.")))?
        .join(&name);
    if tokio::fs::try_exists(&path).await? {
        return Err(Error::Refused(text!(
            "The folder {name} is there already. Use another branch name.",
            name = &name
        )));
    }
    let reference = format!("refs/heads/{branch}");
    if git(&folder, &["rev-parse", "--verify", "--quiet", &reference])
        .await
        .is_ok()
    {
        return Err(Error::Refused(text!(
            "The branch {branch} is there already. Use another name.",
            branch = branch
        )));
    }
    let target = path
        .to_str()
        .ok_or_else(|| Error::Invalid("The branch folder is not UTF-8.".to_owned()))?;
    git(&folder, &["worktree", "add", "-b", branch, target, &base]).await?;
    let (path, repository) = tokio::task::spawn_blocking(move || {
        Ok::<_, std::io::Error>((
            kodosi_os::fs::canonicalize(&path)?,
            kodosi_os::fs::canonicalize(&repository).unwrap_or(repository),
        ))
    })
    .await
    .map_err(std::io::Error::from)??;
    Ok(Worktree {
        path,
        repository,
        branch: branch.to_owned(),
        base,
    })
}

#[cfg(feature = "host")]
async fn main_folder(folder: &Path) -> Option<PathBuf> {
    let common = git(
        folder,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .await
    .ok()
    .map(PathBuf::from)?;
    (common.file_name()? == ".git").then(|| common.parent().map(Path::to_path_buf))?
}

#[cfg(feature = "host")]
pub(crate) async fn remove_unchanged(worktree: Worktree) {
    if tokio::time::timeout(REMOVAL_LIMIT, remove(&worktree))
        .await
        .is_err()
    {
        tracing::debug!(branch = %worktree.branch, "branch folder was kept: Git was slow");
    }
}

#[cfg(feature = "host")]
async fn remove(worktree: &Worktree) {
    // Porcelain v2 describes the checked-out branch, its tip and the files in
    // one read. Any other header or an unrecognized status keeps the folder.
    let clean = format!(
        "# branch.oid {}\0# branch.head {}\0",
        worktree.base, worktree.branch
    );
    let status = [
        "status",
        "--porcelain=v2",
        "--branch",
        "-z",
        "--ignored",
        "--untracked-files=normal",
        "--ignore-submodules=none",
    ];
    if !crate::git::read(&worktree.path, &status, clean.len())
        .await
        .is_ok_and(|bytes| bytes == clean.as_bytes())
    {
        return;
    }
    let Some(path) = worktree.path.to_str() else {
        return;
    };
    let remove = [
        "-c",
        "status.showUntrackedFiles=all",
        "-c",
        "diff.ignoreSubmodules=none",
        "worktree",
        "remove",
        path,
    ];
    if let Err(error) = git(&worktree.repository, &remove).await {
        tracing::debug!(%error, "unchanged worktree was kept");
        return;
    }

    // Another checkout can take the branch after removal. Delete only the
    // original direct ref, conditional on its tip still being the starting commit.
    let reference = format!("refs/heads/{}", worktree.branch);
    let list = [
        "for-each-ref",
        "--format=%(objectname)%(worktreepath)%(symref)",
        &reference,
    ];
    if git(&worktree.repository, &list)
        .await
        .is_ok_and(|value| value == worktree.base)
    {
        let delete = ["update-ref", "--no-deref", "-d", &reference, &worktree.base];
        if let Err(error) = git(&worktree.repository, &delete).await {
            tracing::debug!(%error, "unchanged branch was kept");
        }
    }
}

#[cfg(all(test, feature = "host"))]
#[path = "worktree_tests.rs"]
mod tests;
