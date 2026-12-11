//! Publish immutable browser assets before the release becomes ready.

use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MarketingManifest {
    pub(crate) release: String,
    pub(crate) pages: Vec<MarketingPage>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct MarketingPage {
    pub(crate) path: String,
    pub(crate) script_hashes: Vec<String>,
}

impl MarketingManifest {
    pub(crate) fn load(marketing: &Path) -> io::Result<Option<Self>> {
        let manifest = marketing.join("manifest.json");
        match fs::symlink_metadata(marketing) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Err(invalid("expected a marketing release directory")),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        }
        if !fs::symlink_metadata(&manifest)?.is_file() {
            return Err(invalid("expected a regular marketing manifest"));
        }
        let manifest: Self = serde_json::from_slice(&fs::read(manifest)?)
            .map_err(|error| invalid(error.to_string()))?;
        if manifest.release.len() != 32
            || !manifest
                .release
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(invalid("invalid marketing release identifier"));
        }
        Ok(Some(manifest))
    }

    pub(crate) fn static_path(&self) -> PathBuf {
        Path::new(&self.release).join("_next/static")
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message.into())
}

/// Add files to the archive shared by both colours. Each name becomes visible
/// only after its entire contents are on disk. Only the release init container
/// mounts the archive writable. Readers serve the workspace and marketing
/// assets from separate archive directories.
///
/// # Errors
/// Returns an error if the source is empty, has an unexpected directory or link,
/// a content-hashed name collides, the marketing package is incomplete, or the
/// filesystem cannot publish a file.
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
    entries.sort_by_key(fs::DirEntry::file_name);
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
        publish_file(&path, archive, &target, encoded)?;
    }
    let marketing = source.with_file_name("marketing");
    if let Some(release) = MarketingManifest::load(&marketing)? {
        let mut from = marketing.join("assets");
        let mut to = archive.join("marketing");
        require_asset_dir(&from)?;
        archive_dir(&to)?;
        for component in &release.static_path() {
            from.push(component);
            to.push(component);
            require_asset_dir(&from)?;
            archive_dir(&to)?;
        }
        publish_tree(&from, archive, &to)?;
    }
    Ok(())
}

fn archive_dir(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error)
            if error.kind() == ErrorKind::AlreadyExists && fs::symlink_metadata(path)?.is_dir() =>
        {
            Ok(())
        }
        Err(error) => Err(error),
    }
}

fn require_asset_dir(directory: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(directory)?.is_dir() {
        return Err(invalid("expected a marketing static asset directory"));
    }
    Ok(())
}

fn publish_tree(source: &Path, archive: &Path, target: &Path) -> io::Result<()> {
    let mut entries = fs::read_dir(source)?.peekable();
    if entries.peek().is_none() {
        return Err(invalid("empty marketing static asset directory"));
    }
    for entry in entries {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        if file_type.is_dir() {
            archive_dir(&to)?;
            publish_tree(&from, archive, &to)?;
        } else if file_type.is_file() {
            // The full path is unique to this artifact, including encodings.
            publish_file(&from, archive, &to, false)?;
        } else {
            return Err(invalid("unexpected file in marketing static assets"));
        }
    }
    Ok(())
}

fn publish_file(source: &Path, archive: &Path, target: &Path, encoded: bool) -> io::Result<()> {
    let contents = fs::read(source)?;
    if !target.try_exists()? {
        let mut temp = tempfile::NamedTempFile::new_in(archive)?;
        temp.write_all(&contents)?;
        temp.as_file().sync_all()?;
        match temp.persist_noclobber(target) {
            Ok(_) => return Ok(()),
            Err(error) if error.error.kind() != ErrorKind::AlreadyExists => return Err(error.error),
            Err(_) => {}
        }
    }
    if !fs::symlink_metadata(target)?.is_file() {
        return Err(invalid(format!(
            "expected a regular asset at {}",
            target.display()
        )));
    }
    // A compression library can change its encoding of a workspace file.
    // The uncompressed file remains the authority for its content hash.
    if !encoded && fs::read(target)? != contents {
        return Err(invalid(format!(
            "asset content changed at {}",
            target.display()
        )));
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
