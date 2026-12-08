//! Publish a build's content-hashed workspace assets before its pod becomes ready.

use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::Path;

/// Add files to the archive shared by both colours. Each name becomes visible
/// only after its entire contents are on disk. Only the release init container
/// mounts the archive writable. Readers serve exclusively from its assets subdirectory.
///
/// # Errors
/// Returns an error if the source is empty, has an unexpected directory or link,
/// a content-hashed name collides, or the filesystem cannot publish a file.
pub fn publish(source: &Path, archive: &Path) -> io::Result<()> {
    let assets = archive.join("assets");
    fs::create_dir_all(&assets)?;
    let mut entries = fs::read_dir(source)?.collect::<io::Result<Vec<_>>>()?;
    if entries.is_empty() {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "empty workspace asset build",
        ));
    }
    // Publish the raw file first. A collision must fail before this release
    // can add a different encoding next to the previous release's file.
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if !entry.file_type()?.is_file() {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "expected flat workspace build output",
            ));
        }
        let path = entry.path();
        let encoded = matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("br" | "gz")
        );
        if encoded && !fs::symlink_metadata(path.with_extension(""))?.is_file() {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "encoded workspace asset needs a regular source file",
            ));
        }
        let target = assets.join(entry.file_name());
        let contents = fs::read(entry.path())?;
        if !target.try_exists()? {
            let mut temp = tempfile::NamedTempFile::new_in(archive)?;
            temp.write_all(&contents)?;
            temp.as_file().sync_all()?;
            match temp.persist_noclobber(&target) {
                Ok(_) => continue,
                Err(e) if e.error.kind() != ErrorKind::AlreadyExists => return Err(e.error),
                Err(_) => {}
            }
        }
        // A compression library can change its encoding of the same file.
        // The uncompressed file remains the authority for its content hash.
        if !encoded && fs::read(&target)? != contents {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                format!("workspace asset content changed at {}", target.display()),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_colours_and_a_retry_keep_both_builds_with_no_partial_or_overwritten_asset() {
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        let archive = tempfile::tempdir().unwrap();
        fs::write(old.path().join("palette-old.js"), b"old").unwrap();
        fs::write(new.path().join("palette-new.js"), b"new").unwrap();
        for root in [&old, &new] {
            fs::write(root.path().join("shared.js"), b"shared").unwrap();
        }
        std::thread::scope(|jobs| {
            for root in [&old, &new, &new] {
                jobs.spawn(|| publish(root.path(), archive.path()).unwrap());
            }
        });
        let assets = archive.path().join("assets");
        assert_eq!(fs::read(assets.join("palette-old.js")).unwrap(), b"old");
        assert_eq!(fs::read(assets.join("palette-new.js")).unwrap(), b"new");
        fs::write(new.path().join("shared.js"), b"different").unwrap();
        fs::write(new.path().join("shared.js.br"), b"compression of different").unwrap();
        assert_eq!(
            publish(new.path(), archive.path()).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert!(!assets.join("shared.js.br").exists());
        assert_eq!(fs::read(assets.join("shared.js")).unwrap(), b"shared");
    }
}
