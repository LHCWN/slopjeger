use super::{
    display_path, in_selection, path_bytes, relative_path, source_extension, ContextPath,
    DiscoveryError, Excluded, Exclusions, Inventory, Snapshot, SourceEntry,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub struct FilesystemSnapshot {
    root: PathBuf,
    root_spelling: PathBuf,
    scopes: BTreeSet<PathBuf>,
    git_paths: Option<GitPaths>,
}

struct GitPaths {
    listed: BTreeSet<PathBuf>,
    ancestors: BTreeSet<PathBuf>,
    aliases: BTreeMap<Vec<u8>, Vec<PathBuf>>,
    ignore_case: bool,
    warnings: Vec<DiscoveryError>,
}

impl GitPaths {
    fn contains(&self, path: &Path, directory: bool) -> bool {
        self.listed.contains(path) || (directory && self.ancestors.contains(path))
    }

    fn aliases(&self, path: &Path) -> &[PathBuf] {
        if !self.ignore_case {
            return &[];
        }
        self.aliases
            .get(&folded_path(path))
            .map_or(&[], Vec::as_slice)
    }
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
            git_paths: None,
        })
    }

    /// Positional paths are relative to the scan root, or absolute inside it.
    pub fn select(&mut self, paths: &[PathBuf]) -> io::Result<()> {
        let mut scopes = BTreeSet::new();
        for path in paths {
            // Validate the spelling before canonicalization, which would
            // otherwise silently dereference a link supplied on the CLI.
            let relative = self.relative_selection(path)?;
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

    pub(crate) fn selection(&self) -> Vec<String> {
        if self.is_partial_selection() {
            let mut paths: Vec<_> = self.scopes.iter().map(|path| display_path(path)).collect();
            paths.sort_unstable();
            paths
        } else {
            Vec::new()
        }
    }

    /// Canonical absolute root used by the snapshot.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(super) fn relative_selection(&self, path: &Path) -> io::Result<PathBuf> {
        if path.is_absolute() {
            let relative = path
                .strip_prefix(&self.root_spelling)
                .or_else(|_| path.strip_prefix(&self.root))
                .map_err(|_| outside(path))?;
            relative_path(relative)
        } else {
            relative_path(path)
        }
    }

    pub(super) fn set_git_selection(&mut self, scopes: BTreeSet<PathBuf>) {
        self.scopes = scopes;
    }

    pub(super) fn git_selection_spelling(&self, path: &Path) -> PathBuf {
        if !self
            .git_paths
            .as_ref()
            .is_some_and(|paths| paths.ignore_case)
        {
            return path.to_owned();
        }
        let mut remaining = path.iter().peekable();
        let mut spelling = PathBuf::new();
        while let Some(component) = remaining.next() {
            let Ok(Some(entry)) = case_directory_entry(&self.root.join(&spelling), component)
            else {
                spelling.push(component);
                break;
            };
            spelling.push(entry.file_name());
            if remaining.peek().is_some()
                && (!self.may_allow_path(&spelling, true)
                    || !entry
                        .metadata()
                        .is_ok_and(|metadata| metadata.is_dir() && !is_link(&metadata)))
            {
                break;
            }
        }
        // Keep unresolved components for inventory and discovery error filtering.
        spelling.extend(remaining);
        spelling
    }

    pub(super) fn restrict_to_git_paths(
        &mut self,
        paths: BTreeSet<PathBuf>,
        ignore_case: bool,
        warnings: Vec<DiscoveryError>,
    ) {
        let mut ancestors = BTreeSet::new();
        for path in &paths {
            ancestors.extend(path.ancestors().skip(1).map(Path::to_owned));
        }
        let ignore_case = ignore_case || cfg!(windows);
        let mut aliases: BTreeMap<_, Vec<_>> = BTreeMap::new();
        if ignore_case {
            for path in paths.union(&ancestors) {
                aliases
                    .entry(folded_path(path))
                    .or_default()
                    .push(path.clone());
            }
        }
        self.git_paths = Some(GitPaths {
            listed: paths,
            ancestors,
            aliases,
            ignore_case,
            warnings,
        });
    }

    fn may_allow_path(&self, path: &Path, directory: bool) -> bool {
        self.git_paths.as_ref().is_none_or(|paths| {
            paths.contains(path, directory)
                || paths
                    .aliases(path)
                    .iter()
                    .any(|alias| paths.contains(alias, directory))
        })
    }

    fn allows_path(&self, path: &Path, directory: bool) -> io::Result<bool> {
        let Some(paths) = &self.git_paths else {
            return Ok(true);
        };
        if paths.contains(path, directory) {
            return Ok(true);
        }
        for alias in paths.aliases(path) {
            if paths.contains(alias, directory) && Self::matches_case_move(&self.root, path, alias)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn matches_case_move(root: &Path, path: &Path, listed: &Path) -> io::Result<bool> {
        let mut parent = root.to_owned();
        for (actual, indexed) in path.iter().zip(listed.iter()) {
            if actual != indexed
                && case_directory_entry(&parent, indexed)
                    .map_err(|error| at(path, error))?
                    .is_none_or(|entry| entry.file_name() != actual)
            {
                return Ok(false);
            }
            parent.push(actual);
        }
        Ok(true)
    }

    fn has_directory_spelling(&self, path: &Path) -> io::Result<bool> {
        let mut parent = self.root.clone();
        for component in path {
            let mut found = false;
            for entry in fs::read_dir(&parent).map_err(|error| at(path, error))? {
                if entry.map_err(|error| at(path, error))?.file_name() == component {
                    found = true;
                    break;
                }
            }
            if !found {
                return Ok(false);
            }
            parent.push(component);
        }
        Ok(true)
    }

    pub(super) fn has_selectable_git_path(&self, path: &Path) -> io::Result<bool> {
        if !self.may_allow_path(path, true) {
            return Ok(false);
        }
        match self.unlinked_metadata(path) {
            Ok(Some(item)) if item.is_dir() || item.is_file() => {
                self.allows_path(path, item.is_dir())
            }
            Ok(_) => Ok(false),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(false)
            }
            Err(error) => Err(error),
        }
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
        self.read_file(&SourceEntry {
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

    pub(super) fn unlinked_metadata(&self, path: &Path) -> io::Result<Option<Metadata>> {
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
        self.inventory_selected(exclusions, extensions, None)
    }

    fn inventory_selected(
        &self,
        exclusions: &Exclusions,
        extensions: &[String],
        paths: Option<&Exclusions>,
    ) -> io::Result<Inventory> {
        let mut inventory = Inventory::default();
        if let Some(paths) = &self.git_paths {
            let scopes: Vec<_> = self.scopes.iter().map(|scope| path_bytes(scope)).collect();
            inventory.discovery_errors.extend(
                paths
                    .warnings
                    .iter()
                    .filter(|warning| warning.in_scope(&scopes, exclusions))
                    .cloned(),
            );
        }
        let mut pending = vec![PathBuf::new()];
        while let Some(path) = pending.pop() {
            if !in_selection(&self.scopes, &path)
                || !self.may_allow_path(&path, true)
                || paths.is_some_and(|paths| {
                    !exclusions.matches(&path) && !paths.could_include_subtree(&path_bytes(&path))
                })
            {
                continue;
            }
            if let Err(error) =
                self.inventory_path(&path, exclusions, extensions, &mut inventory, &mut pending)
            {
                if self.git_paths.is_none() {
                    return Err(error);
                }
                inventory
                    .discovery_errors
                    .push(DiscoveryError::at(path_bytes(&path), true, error));
            }
        }
        // The Git walk and filesystem inventory can encounter the same inaccessible subtree.
        let mut reported = BTreeSet::new();
        inventory.discovery_errors.retain(|error| {
            error
                .path
                .as_ref()
                .is_none_or(|path| reported.insert((path.clone(), error.subtree)))
        });
        if let Some(paths) = paths {
            inventory.retain_entries(paths);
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
        let check_discovery = || {
            if let Some(paths) = &self.git_paths {
                let raw = path_bytes(&path);
                if let Some(gap) = paths.warnings.iter().find(|gap| gap.affects(&raw)) {
                    return Err(io::Error::other(&*gap.message));
                }
            }
            Ok(None)
        };
        if !self.may_allow_path(&path, true) {
            return check_discovery();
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
        if !self.allows_path(&path, metadata.is_dir())? {
            return check_discovery();
        }
        if self
            .git_paths
            .as_ref()
            .is_some_and(|paths| paths.ignore_case)
            && !self.has_directory_spelling(&path)?
        {
            return Ok(None);
        }
        #[cfg(windows)]
        if self.git_paths.is_none()
            && fs::canonicalize(self.root.join(&path))? != self.root.join(&path)
        {
            // Match the spelling required by the primary inventory even on a
            // case-insensitive filesystem.
            return Ok(None);
        }
        if metadata.is_dir() {
            Ok(Some(ContextPath::Directory))
        } else if metadata.is_file()
            && (extensions.is_empty() || source_extension(&path, extensions))
        {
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
        if !self.allows_path(&entry.path, false)? {
            return Err(at(
                &entry.path,
                io::Error::other("file is absent from the Git worktree inventory"),
            ));
        }
        self.read_file(entry)
    }
}

impl FilesystemSnapshot {
    fn inventory_path(
        &self,
        path: &Path,
        exclusions: &Exclusions,
        extensions: &[String],
        inventory: &mut Inventory,
        pending: &mut Vec<PathBuf>,
    ) -> io::Result<()> {
        let absolute = self.root.join(path);
        let source = source_extension(path, extensions);
        let excluded = exclusions.matches(path);
        let metadata = match fs::symlink_metadata(&absolute) {
            Ok(metadata) => metadata,
            Err(_) if self.git_paths.is_some() && excluded => {
                inventory.excluded.push(Excluded {
                    path: display_path(path),
                    reason: "excluded_path",
                });
                return Ok(());
            }
            Err(error) => return Err(at(path, error)),
        };
        let link = is_link(&metadata);
        let directory = metadata.is_dir() && !link;
        if excluded {
            // Excluded files need no spelling reconciliation or content probe.
            if (metadata.is_dir() || source || link) && self.may_allow_path(path, directory) {
                let reason = if link {
                    "symbolic_link"
                } else {
                    "excluded_path"
                };
                inventory.excluded.push(Excluded {
                    path: display_path(path),
                    reason,
                });
            }
            return Ok(());
        }
        if !self.allows_path(path, directory)? {
            return Ok(());
        }
        let reason = if link {
            Some("symbolic_link")
        } else if directory {
            self.metadata(path)?;
            let mut children = fs::read_dir(&absolute)
                .map_err(|error| at(path, error))?
                .map(|entry| {
                    entry
                        .map(|entry| path.join(entry.file_name()))
                        .map_err(|error| at(path, error))
                })
                .collect::<io::Result<Vec<_>>>()?;
            children.sort_unstable_by(|left, right| right.cmp(left));
            pending.extend(children);
            None
        } else if source && metadata.is_file() {
            inventory.files.push(SourceEntry {
                path: path.to_owned(),
                size: metadata.len(),
                metadata: Some(metadata),
            });
            return Ok(());
        } else {
            source.then_some("non_regular_file")
        };
        if let Some(reason) = reason {
            inventory.excluded.push(Excluded {
                path: display_path(path),
                reason,
            });
        }
        Ok(())
    }

    fn read_file(&self, entry: &SourceEntry) -> io::Result<Vec<u8>> {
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

fn case_directory_entry(parent: &Path, name: &OsStr) -> io::Result<Option<fs::DirEntry>> {
    let folded = folded_name(name);
    let mut matched = None;
    let mut ambiguous = false;
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let spelling = entry.file_name();
        if spelling == name {
            return Ok(Some(entry));
        }
        if folded_name(&spelling) == folded {
            ambiguous |= matched.replace(entry).is_some();
        }
    }
    Ok(matched.filter(|_| !ambiguous))
}

pub(super) fn folded_name(name: &OsStr) -> Vec<u8> {
    name.to_str().map_or_else(
        || name.as_encoded_bytes().to_ascii_lowercase(),
        |name| name.to_lowercase().into_bytes(),
    )
}

pub(super) fn folded_path(path: &Path) -> Vec<u8> {
    path.iter().map(folded_name).collect::<Vec<_>>().join(&b'/')
}

pub(super) fn is_link(metadata: &Metadata) -> bool {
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
