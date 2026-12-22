use std::io::Read as _;

use super::*;

fn real_tempdir() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let real = canonicalize(root.path()).unwrap();
    (root, real)
}

#[test]
fn private_folders_and_files_are_the_users_alone_whoever_makes_them_first() {
    let (_root, real) = real_tempdir();
    assert!(create_private_dir(Path::new("relative")).is_err());
    assert!(create_private_dir(&real.join("a/../b")).is_err());
    let barrier = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for index in 0..32 {
                    barrier.wait();
                    create_private_dir(&real.join(format!("race-{index}/core"))).unwrap();
                }
            });
        }
    });
    let path = real.join("race-0/value");
    write_private(&path, b"first").unwrap();
    write_private(&path, b"second").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"second");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        for index in 0..32 {
            let parent = real.join(format!("race-{index}"));
            assert_eq!((mode(&parent), mode(&parent.join("core"))), (0o700, 0o700));
        }
        assert_eq!(mode(&path), 0o600);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(open_private(&path).is_err());
    }
}

#[test]
fn a_file_beneath_a_folder_is_a_regular_file_in_it() {
    let (_root, real) = real_tempdir();
    std::fs::create_dir(real.join("folder")).unwrap();
    std::fs::write(real.join("folder/file"), b"content").unwrap();
    let root = open_dir(&real).unwrap();
    let folder = open_dir_beneath(&root, "folder").unwrap();
    let mut text = String::new();
    let mut file = open_file_beneath(&folder, "file").unwrap();
    file.read_to_string(&mut text).unwrap();
    assert_eq!(text, "content");
    for name in ["", ".", "..", "a/b", "a\\b"] {
        assert!(open_file_beneath(&folder, name).is_err());
    }
    assert!(open_file_beneath(&root, "folder").is_err());
}

#[cfg(unix)]
#[test]
fn private_storage_refuses_links_without_touching_the_target() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let (_root, real) = real_tempdir();
    let target = real.join("target");
    std::fs::create_dir(&target).unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o750)).unwrap();
    symlink(&target, real.join("link")).unwrap();
    assert!(create_private_dir(&real.join("link/core")).is_err());
    assert!(!target.join("core").exists());
    let mode = std::fs::metadata(&target).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o750);
    std::fs::write(target.join("file"), b"x").unwrap();
    symlink(target.join("file"), real.join("file-link")).unwrap();
    assert!(open_private(&real.join("file-link")).is_err());
    let root = open_dir(&real).unwrap();
    assert!(open_dir_beneath(&root, "link").is_err());
    assert!(open_file_beneath(&root, "file-link").is_err());
}

#[cfg(unix)]
#[test]
fn a_file_url_names_a_folder_only_of_this_computer() {
    let here = crate::process::host_name().unwrap();
    let folder = |host: &str| path_from_file_url(host, "/home/ada");
    for host in ["", "LOCALHOST", &here] {
        assert_eq!(folder(host), Some(PathBuf::from("/home/ada")), "{host}");
    }
    assert_eq!(folder("another-computer.invalid"), None);
}
