use super::{
    display_path, relative_path, source_extension, ContextPath, Excluded, Exclusions, Inventory,
    Snapshot, SourceEntry,
};
use std::collections::BTreeSet;
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub struct FilesystemSnapshot {
    root: PathBuf,
    root_spelling: PathBuf,
    scopes: BTreeSet<PathBuf>,
}

impl FilesystemSnapshot {
    pub fn new(root: &Path) -> io::Result<Self> {
        let root_spelling = std::path::absolute(root)?;
        let root = fs::canonicalize(root).map_err(|error| at(root, error))?;
        if !root.is_dir() {
            return Err(io::Error::other(format!(
                "scan root is not a directory: {}",
                root.display()
            )));
        }
        Ok(Self {
            root,
            root_spelling,
            scopes: BTreeSet::new(),
        })
    }

    /// Positional paths are relative to the scan root, or absolute inside it.
    pub fn select(&mut self, paths: &[PathBuf]) -> io::Result<()> {
        let mut scopes = BTreeSet::new();
        for path in paths {
            // Validate the spelling before canonicalization, which would
            // otherwise silently dereference a link supplied on the CLI.
            let relative = if path.is_absolute() {
                let relative = path
                    .strip_prefix(&self.root_spelling)
                    .or_else(|_| path.strip_prefix(&self.root))
                    .map_err(|_| outside(path))?;
                relative_path(relative)?
            } else {
                relative_path(path)?
            };
            let metadata = self.metadata(&relative)?;
            if !metadata.is_file() && !metadata.is_dir() {
                return Err(at(
                    path,
                    io::Error::other("expected a regular file or directory"),
                ));
            }
            let canonical = fs::canonicalize(self.root.join(&relative))?;
            scopes.insert(
                canonical
                    .strip_prefix(&self.root)
                    .map_err(|_| outside(path))?
                    .to_owned(),
            );
        }
        self.scopes = scopes;
        Ok(())
    }

    pub fn is_partial_selection(&self) -> bool {
        !self.scopes.is_empty() && !self.scopes.contains(Path::new(""))
    }

    /// Read a root policy file via the same provider as the source files.
    pub fn read_policy(&self, name: &str, limit: u64) -> io::Result<Option<Vec<u8>>> {
        let relative = relative_path(Path::new(name))?;
        let metadata = match self.metadata(&relative) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if !metadata.is_file() || metadata.len() > limit {
            return Err(at(
                Path::new(name),
                io::Error::other("expected a regular policy file within the byte limit"),
            ));
        }
        self.read(&SourceEntry {
            path: relative,
            size: metadata.len(),
            metadata: Some(metadata),
        })
        .map(Some)
    }

    fn metadata(&self, path: &Path) -> io::Result<Metadata> {
        self.unlinked_metadata(path)?.ok_or_else(|| {
            at(
                path,
                io::Error::other("symbolic links and reparse points are outside scan scope"),
            )
        })
    }

    fn unlinked_metadata(&self, path: &Path) -> io::Result<Option<Metadata>> {
        let mut absolute = self.root.clone();
        let mut metadata = fs::symlink_metadata(&absolute).map_err(|error| at(path, error))?;
        if is_link(&metadata) {
            return Ok(None);
        }
        for component in path {
            absolute.push(component);
            metadata = fs::symlink_metadata(&absolute).map_err(|error| at(path, error))?;
            if is_link(&metadata) {
                return Ok(None);
            }
        }
        Ok(Some(metadata))
    }
}

impl Snapshot for FilesystemSnapshot {
    fn inventory(&self, exclusions: &Exclusions, extensions: &[String]) -> io::Result<Inventory> {
        let mut inventory = Inventory::default();
        let mut pending = vec![PathBuf::new()];
        while let Some(path) = pending.pop() {
            if !self.scopes.is_empty()
                && !self
                    .scopes
                    .iter()
                    .any(|scope| scope.starts_with(&path) || path.starts_with(scope))
            {
                continue;
            }
            let absolute = self.root.join(&path);
            let metadata = fs::symlink_metadata(&absolute).map_err(|error| at(&path, error))?;
            let source = source_extension(&path, extensions);
            let reason = if is_link(&metadata) {
                Some("symbolic_link")
            } else if exclusions.matches(&path) && (metadata.is_dir() || source) {
                Some("excluded_path")
            } else if metadata.is_dir() {
                self.metadata(&path)?;
                let mut children = fs::read_dir(&absolute)
                    .map_err(|error| at(&path, error))?
                    .map(|entry| {
                        entry
                            .map(|entry| path.join(entry.file_name()))
                            .map_err(|error| at(&path, error))
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                children.sort_unstable_by(|left, right| right.cmp(left));
                pending.extend(children);
                None
            } else if source && metadata.is_file() {
                inventory.files.push(SourceEntry {
                    path,
                    size: metadata.len(),
                    metadata: Some(metadata),
                });
                continue;
            } else if source {
                Some("non_regular_file")
            } else {
                None
            };
            if let Some(reason) = reason {
                inventory.excluded.push(Excluded {
                    path: display_path(&path),
                    reason,
                });
            }
        }
        Ok(inventory)
    }
    fn context_path(
        &self,
        path: &Path,
        exclusions: &Exclusions,
        extensions: &[String],
    ) -> io::Result<Option<ContextPath>> {
        let path = relative_path(path)?;
        if exclusions.includes(&path) {
            return Ok(None);
        }
        let metadata = match self.unlinked_metadata(&path) {
            Ok(Some(metadata)) => metadata,
            Ok(None) => return Ok(None),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        #[cfg(windows)]
        if fs::canonicalize(self.root.join(&path))? != self.root.join(&path) {
            // Match the spelling required by the primary inventory even on a
            // case-insensitive filesystem.
            return Ok(None);
        }
        if metadata.is_dir() {
            Ok(Some(ContextPath::Directory))
        } else if metadata.is_file() && source_extension(&path, extensions) {
            Ok(Some(ContextPath::File(Box::new(SourceEntry {
                path,
                size: metadata.len(),
                metadata: Some(metadata),
            }))))
        } else {
            Ok(None)
        }
    }

    fn read(&self, entry: &SourceEntry) -> io::Result<Vec<u8>> {
        let path = relative_path(&entry.path)?;
        let read = || {
            let before = self.metadata(&path)?;
            let absolute = fs::canonicalize(self.root.join(&path))?;
            if !absolute.starts_with(&self.root) {
                return Err(outside(&path));
            }
            if !before.is_file()
                || before.len() != entry.size
                || entry
                    .metadata
                    .as_ref()
                    .is_some_and(|metadata| !same_file(metadata, &before))
            {
                return Err(changed());
            }
            let mut file = File::open(absolute)?;
            if !same_file(&before, &file.metadata()?) {
                return Err(changed());
            }
            let mut bytes = Vec::new();
            (&mut file)
                .take(entry.size.saturating_add(1))
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 != entry.size
                || !same_file(&before, &file.metadata()?)
                || !same_file(&before, &self.metadata(&path)?)
            {
                return Err(changed());
            }
            Ok(bytes)
        };
        read().map_err(|error| at(&path, error))
    }
}

fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
}

fn same_file(before: &Metadata, after: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if before.dev() != after.dev()
            || before.ino() != after.ino()
            || before.ctime() != after.ctime()
            || before.ctime_nsec() != after.ctime_nsec()
        {
            return false;
        }
    }
    after.is_file()
        && before.len() == after.len()
        && before.modified().ok() == after.modified().ok()
        && before.created().ok() == after.created().ok()
}

fn changed() -> io::Error {
    io::Error::other("source changed between inventory and read")
}

fn outside(path: &Path) -> io::Error {
    at(path, io::Error::other("path is outside the scan root"))
}

fn at(path: &Path, error: io::Error) -> io::Error {
    let path = display_path(path);
    let path = if path.is_empty() { "." } else { &path };
    io::Error::new(error.kind(), format!("{path}: {error}"))
}
