//! Filesystem implementation of the `Files` port.
//!
//! Layout under the data directory:
//! - `media/`    content-addressed, write-once media (`<sha256>.<ext>`)
//! - `exports/`  exported crates
//! - `imports/`  drop a crate here to import it
//! - `tmp/`      staging for atomic writes
//!
//! Every write goes to `tmp/` first and is renamed into place, so a crash never leaves a
//! half-written media file or package behind.

use application::ports::{Files, PackageInfo, PortError, PortResult};
use domain::export::{CHECKSUM_FILE, is_safe_relative_path};
use domain::media::MAX_MEDIA_BYTES;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_PACKAGE_FILES: usize = 2000;
const MAX_PACKAGE_BYTES: u64 = 256 * 1024 * 1024;
const PACKAGE_ROOTS: [&str; 2] = ["exports", "imports"];
static STAGING: AtomicU64 = AtomicU64::new(0);

fn storage(error: impl std::fmt::Display) -> PortError {
    PortError::Storage(error.to_string())
}

fn rejected(reason: impl Into<String>) -> PortError {
    PortError::Rejected(reason.into())
}

/// `<64 hex>.<ext>`: the only shape a media file name can have.
fn is_media_name(name: &str) -> bool {
    match name.split_once('.') {
        Some((hash, extension)) => {
            hash.len() == 64
                && hash
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
                && (2..=4).contains(&extension.len())
                && extension.chars().all(|c| c.is_ascii_lowercase())
        }
        None => false,
    }
}

fn is_dir_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
}

#[derive(Clone)]
pub struct FsFiles {
    root: PathBuf,
}

impl FsFiles {
    pub fn open(root: &Path) -> PortResult<Self> {
        for dir in ["media", "exports", "imports", "tmp"] {
            fs::create_dir_all(root.join(dir)).map_err(storage)?;
        }
        let root = root.canonicalize().map_err(storage)?;
        // Leftovers from an interrupted write are never referenced by anything.
        if let Ok(entries) = fs::read_dir(root.join("tmp")) {
            for entry in entries.flatten() {
                let _ = if entry.path().is_dir() {
                    fs::remove_dir_all(entry.path())
                } else {
                    fs::remove_file(entry.path())
                };
            }
        }
        Ok(Self { root })
    }

    fn staging_path(&self) -> PathBuf {
        let unique = STAGING.fetch_add(1, Ordering::Relaxed);
        self.root
            .join("tmp")
            .join(format!("{}-{unique}", std::process::id()))
    }

    fn put_media_sync(&self, file_name: &str, bytes: &[u8]) -> PortResult<()> {
        if !is_media_name(file_name) {
            return Err(rejected(format!("`{file_name}` is not a media file name")));
        }
        let target = self.root.join("media").join(file_name);
        if target.exists() {
            return Ok(()); // Same name means same content: nothing to overwrite.
        }
        let staged = self.staging_path();
        fs::write(&staged, bytes).map_err(storage)?;
        fs::rename(&staged, &target).map_err(storage)
    }

    fn media_sync(&self, file_name: &str) -> PortResult<Option<Vec<u8>>> {
        if !is_media_name(file_name) {
            return Ok(None);
        }
        match fs::read(self.root.join("media").join(file_name)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(storage(error)),
        }
    }

    fn write_package_sync(
        &self,
        dir_name: &str,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> PortResult<String> {
        if !is_dir_name(dir_name) {
            return Err(rejected(format!("`{dir_name}` is not a safe package name")));
        }
        let staged = self.staging_path();
        for (path, bytes) in files {
            if !is_safe_relative_path(path) {
                return Err(rejected(format!("`{path}` is not a safe relative path")));
            }
            let target = staged.join(path);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(storage)?;
            }
            fs::write(&target, bytes).map_err(storage)?;
        }
        let target = self.root.join("exports").join(dir_name);
        let previous = self.staging_path();
        let had_previous = target.exists();
        if had_previous {
            fs::rename(&target, &previous).map_err(storage)?;
        }
        if let Err(error) = fs::rename(&staged, &target) {
            // Roll back: put the previous export back where it was.
            if had_previous {
                let _ = fs::rename(&previous, &target);
            }
            let _ = fs::remove_dir_all(&staged);
            return Err(storage(error));
        }
        if had_previous {
            let _ = fs::remove_dir_all(&previous);
        }
        Ok(target.display().to_string())
    }

    /// `exports/<dir>` or `imports/<dir>`, resolved without ever following user input upward.
    fn package_dir(&self, name: &str) -> PortResult<PathBuf> {
        let (root, dir) = name
            .split_once('/')
            .ok_or_else(|| rejected("package name must be exports/<name> or imports/<name>"))?;
        if !PACKAGE_ROOTS.contains(&root) || !is_dir_name(dir) {
            return Err(rejected(
                "package name must be exports/<name> or imports/<name>",
            ));
        }
        let path = self.root.join(root).join(dir);
        if !path.is_dir() {
            return Err(PortError::NotFound(format!("package {name}")));
        }
        Ok(path)
    }

    fn read_package_sync(&self, name: &str) -> PortResult<BTreeMap<String, Vec<u8>>> {
        let base = self.package_dir(name)?;
        let mut files = BTreeMap::new();
        let mut total = 0u64;
        let mut pending = vec![base.clone()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(&dir).map_err(storage)? {
                let entry = entry.map_err(storage)?;
                let path = entry.path();
                let file_name = entry.file_name().to_string_lossy().to_string();
                // Build output and editor/OS droppings are not part of a package.
                if file_name == "target" || file_name == "Cargo.lock" || file_name.starts_with('.')
                {
                    continue;
                }
                let metadata = fs::symlink_metadata(&path).map_err(storage)?;
                if metadata.file_type().is_symlink() {
                    return Err(rejected(format!("`{file_name}` is a symbolic link")));
                }
                if metadata.is_dir() {
                    pending.push(path);
                    continue;
                }
                let relative = path.strip_prefix(&base).map_err(storage)?;
                let relative: Vec<String> = relative
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().to_string())
                    .collect();
                let relative = relative.join("/");
                if !is_safe_relative_path(&relative) {
                    return Err(rejected(format!(
                        "`{relative}` is not a safe relative path"
                    )));
                }
                total += metadata.len();
                if metadata.len() > MAX_MEDIA_BYTES
                    || total > MAX_PACKAGE_BYTES
                    || files.len() >= MAX_PACKAGE_FILES
                {
                    return Err(rejected("package is too large"));
                }
                files.insert(relative, fs::read(&path).map_err(storage)?);
            }
        }
        Ok(files)
    }

    fn packages_sync(&self) -> PortResult<Vec<PackageInfo>> {
        let mut packages = Vec::new();
        for root in PACKAGE_ROOTS {
            for entry in fs::read_dir(self.root.join(root))
                .map_err(storage)?
                .flatten()
            {
                let name = entry.file_name().to_string_lossy().to_string();
                let path = entry.path();
                if is_dir_name(&name)
                    && path.join(CHECKSUM_FILE).is_file()
                    && path.join("asset/manifest.json").is_file()
                {
                    packages.push(PackageInfo {
                        name: format!("{root}/{name}"),
                        path: path.display().to_string(),
                    });
                }
            }
        }
        packages.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(packages)
    }

    /// Filesystem work is blocking; keep it off the async executor threads.
    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(FsFiles) -> PortResult<T> + Send + 'static,
    ) -> PortResult<T> {
        let files = self.clone();
        tokio::task::spawn_blocking(move || work(files))
            .await
            .map_err(storage)?
    }
}

impl Files for FsFiles {
    async fn put_media(&self, file_name: &str, bytes: &[u8]) -> PortResult<()> {
        let (file_name, bytes) = (file_name.to_string(), bytes.to_vec());
        self.blocking(move |files| files.put_media_sync(&file_name, &bytes))
            .await
    }

    async fn media(&self, file_name: &str) -> PortResult<Option<Vec<u8>>> {
        let file_name = file_name.to_string();
        self.blocking(move |files| files.media_sync(&file_name))
            .await
    }

    async fn has_media(&self, file_name: &str) -> PortResult<bool> {
        Ok(is_media_name(file_name) && self.root.join("media").join(file_name).is_file())
    }

    async fn write_package(
        &self,
        dir_name: &str,
        package: &BTreeMap<String, Vec<u8>>,
    ) -> PortResult<String> {
        let (dir_name, package) = (dir_name.to_string(), package.clone());
        self.blocking(move |files| files.write_package_sync(&dir_name, &package))
            .await
    }

    async fn read_package(&self, name: &str) -> PortResult<BTreeMap<String, Vec<u8>>> {
        let name = name.to_string();
        self.blocking(move |files| files.read_package_sync(&name))
            .await
    }

    async fn packages(&self) -> PortResult<Vec<PackageInfo>> {
        self.blocking(|files| files.packages_sync()).await
    }
}
