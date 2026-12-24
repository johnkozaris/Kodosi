//! Puts a file that came from another device beside the others, and over none of them.

use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use crate::terminal::{SentFile, numbered, numbers};

pub(super) async fn place(folder: &Path, file: &SentFile) -> io::Result<PathBuf> {
    let (folder, name, bytes) = (folder.to_owned(), file.name.clone(), file.bytes.clone());
    tokio::task::spawn_blocking(move || {
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            // Match normal file creation in the working folder, including the process umask.
            builder.permissions(std::fs::Permissions::from_mode(0o666));
        }
        let mut staged = builder.suffix(".part").tempfile_in(&folder)?;
        staged.write_all(&bytes)?;
        for number in numbers() {
            let path = folder.join(numbered(&name, number));
            match staged.persist_noclobber(&path) {
                Ok(_) => return Ok(path),
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                    staged = error.file;
                }
                Err(error) => return Err(error.error),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    })
    .await?
}
