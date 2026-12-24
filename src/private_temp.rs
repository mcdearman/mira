//! Folders of temporary files that are this user's alone.
//!
//! The engine copies plugin libraries before it opens them (so that a rebuilt one can replace
//! the file), and writes screenshots and logs for the MCP server. On a system whose temporary
//! folder is shared between users (Linux's `/tmp`), a folder there with a name anyone could
//! guess could be made first by someone else, who could then put their own library where the
//! engine is about to open one. So each such folder is made, or checked, as this user's and
//! no one else's: on Unix, owned by the user, a folder and not a link, and readable and
//! writable by nobody else; elsewhere the temporary folder is the user's own already.

use std::path::PathBuf;

/// The folder `name` in the temporary folder, made if it isn't there, and checked to be this
/// user's alone. An error if it is someone else's, or can't be made so.
pub fn private_temp(name: &str) -> std::io::Result<PathBuf> {
    // An Android app may write only in its own folder: the system's temporary folder isn't its.
    #[cfg(target_os = "android")]
    let dir = crate::window::android_files().map_or_else(std::env::temp_dir, |files| files.join("tmp")).join(name);
    #[cfg(not(target_os = "android"))]
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir)?;
    keep_private(&dir)?;
    Ok(dir)
}

#[cfg(unix)]
fn keep_private(dir: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let refused = |why: &str| std::io::Error::new(std::io::ErrorKind::PermissionDenied, format!("{}: {why}", dir.display()));
    let found = std::fs::symlink_metadata(dir)?;
    if !found.is_dir() {
        return Err(refused("not a folder (a link, perhaps), so it is not used"));
    }
    // Only its owner may change its permissions: someone else's folder fails here.
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    let found = std::fs::symlink_metadata(dir)?;
    if found.mode() & 0o077 != 0 {
        return Err(refused("others can reach it, so it is not used"));
    }
    // A folder this process made is owned as what it makes is: compare with a file of its own.
    // A name of this call's own: threads asking at once mustn't take each other's away.
    static PROBES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let probe = dir.join(format!(".mine-{}-{}", std::process::id(), PROBES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::write(&probe, b"")?;
    let mine = std::fs::metadata(&probe)?.uid();
    let _ = std::fs::remove_file(&probe);
    if found.uid() != mine {
        return Err(refused("someone else's, so it is not used"));
    }
    Ok(())
}

#[cfg(not(unix))]
fn keep_private(_dir: &std::path::Path) -> std::io::Result<()> {
    // Windows gives each user a temporary folder of their own.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Many threads asking for the same folder at once each have it.
    #[test]
    fn threads_asking_at_once_each_have_the_folder() {
        let name = format!("mira-private-many-{}", std::process::id());
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    for _ in 0..20 {
                        private_temp(&name).expect("the folder");
                    }
                });
            }
        });
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join(&name));
    }

    #[test]
    fn a_private_folder_is_made_and_kept_to_its_user() {
        let dir = private_temp(&format!("mira-private-test-{}", std::process::id())).unwrap();
        assert!(dir.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Opened up by someone, it is closed again when next asked for.
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
            let again = private_temp(dir.file_name().unwrap().to_str().unwrap()).unwrap();
            assert_eq!(std::fs::metadata(&again).unwrap().permissions().mode() & 0o077, 0);
            // A link where the folder should be is refused.
            let link = std::env::temp_dir().join(format!("mira-private-link-{}", std::process::id()));
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(&dir, &link).unwrap();
            assert!(private_temp(link.file_name().unwrap().to_str().unwrap()).is_err());
            let _ = std::fs::remove_file(&link);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
