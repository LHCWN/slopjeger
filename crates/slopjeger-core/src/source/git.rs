use super::filesystem::{folded_name, folded_path, is_link};
use super::{
    display_path, display_path_bytes, in_raw_selection, path_below, path_bytes, relative_path,
    source_extension, ContextPath, DiscoveryError, Excluded, Exclusions, FilesystemSnapshot,
    Inventory, Snapshot, SourceEntry, UnrepresentableSource,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gix::bstr::ByteSlice;
use gix::object::tree::EntryKind;
use gix::ObjectId;

/// Independent sources for a comparison under one scan root and selection.
pub struct GitSnapshots {
    base: GitRevisionSnapshot,
    worktree: FilesystemSnapshot,
    ignore_case: bool,
}

impl GitSnapshots {
    /// Resolve a local commit and inventory the worktree's tracked and
    /// non-ignored untracked paths. File contents are read on demand.
    pub fn open(root: &Path, revision: &OsStr) -> io::Result<Self> {
        let mut worktree = FilesystemSnapshot::new(root)?;
        let root = fs::canonicalize(root)?;
        let repository = open_repository(&root)?;
        let checkout = repository
            .workdir()
            .ok_or_else(|| invalid("Git comparison requires a worktree"))?;
        let checkout = fs::canonicalize(checkout)?;
        let scope = root
            .strip_prefix(&checkout)
            .map_err(|_| invalid("scan root is outside the Git worktree"))?;
        let scope_bytes = path_bytes(scope);
        let commit = resolve_commit(&repository, revision, &scope_bytes)?;
        let revision = commit.id.to_string();
        let (tree, root_error) = match commit.tree() {
            Ok(tree) => (Some(tree.id), None),
            Err(error) => (None, Some(error.to_string())),
        };
        drop(commit);
        let ignore_case = repository
            .config_snapshot()
            .boolean("core.ignorecase")
            .unwrap_or(false)
            || cfg!(windows);
        let (paths, warnings) =
            worktree_paths(&repository, &worktree, &checkout, scope, ignore_case);
        worktree.restrict_to_git_paths(paths, ignore_case, warnings);
        let mut base = GitRevisionSnapshot {
            repository: repository.into_sync(),
            revision,
            tree,
            root_error,
            trees: Mutex::default(),
            scopes: BTreeSet::new(),
        };
        if !scope.as_os_str().is_empty() && base.root_error.is_none() {
            let (_, entry) = base.selected_entry(&checkout, scope, ignore_case);
            match entry {
                Ok(Some(TreeEntry::Directory { object })) => base.tree = Some(object),
                Ok(_) => base.tree = None,
                Err(error) => {
                    base.tree = None;
                    base.root_error = Some(error.to_string());
                }
            }
        }
        Ok(Self {
            base,
            worktree,
            ignore_case,
        })
    }

    /// Select the same root-relative paths on both sides. A path may exist
    /// only at the base or only in the worktree.
    pub fn select(&mut self, paths: &[PathBuf]) -> io::Result<()> {
        let mut base_scopes = BTreeSet::new();
        let mut worktree_scopes = BTreeSet::new();
        for path in paths {
            let path = self.worktree.relative_selection(path)?;
            let worktree_path = self.worktree.git_selection_spelling(&path);
            let (base_path, base_entry) =
                self.base
                    .selected_entry(self.worktree.root(), &path, self.ignore_case);
            if !path.as_os_str().is_empty()
                && !matches!(
                    base_entry,
                    Ok(Some(TreeEntry::Directory { .. } | TreeEntry::Blob { .. })) | Err(_)
                )
                && !self.worktree.has_selectable_git_path(&worktree_path)?
            {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{} is absent from both Git snapshots", display_path(&path)),
                ));
            }
            base_scopes.insert(base_path);
            worktree_scopes.insert(worktree_path);
        }
        self.worktree.set_git_selection(worktree_scopes);
        self.base.scopes = base_scopes;
        Ok(())
    }

    pub fn base(&self) -> &GitRevisionSnapshot {
        &self.base
    }

    pub fn worktree(&self) -> &FilesystemSnapshot {
        &self.worktree
    }
}

/// A commit tree with source reads addressed by immutable Git object IDs.
pub struct GitRevisionSnapshot {
    repository: gix::ThreadSafeRepository,
    revision: String,
    tree: Option<ObjectId>,
    root_error: Option<String>,
    trees: Mutex<BTreeMap<ObjectId, CachedTree>>,
    scopes: BTreeSet<PathBuf>,
}

type TreeEntries = BTreeMap<Vec<u8>, TreeEntry>;
type CachedTree = Result<Arc<TreeEntries>, String>;

impl GitRevisionSnapshot {
    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub(crate) fn read_policy(&self, name: &str, limit: u64) -> io::Result<Option<Vec<u8>>> {
        let path = relative_path(Path::new(name))?;
        let object = match self.entry(&path_bytes(&path))? {
            None => return Ok(None),
            Some(TreeEntry::Blob { object }) => object,
            _ => return Err(invalid("expected a regular policy file")),
        };
        let size = blob_size(&self.repository.to_thread_local(), object)
            .ok_or_else(|| invalid("policy blob is missing or unreadable"))?;
        if size > limit {
            return Err(invalid("policy file exceeds the byte limit"));
        }
        self.read(&blob_entry(&path, Some(size))).map(Some)
    }

    fn tree_entries(
        &self,
        repository: &gix::Repository,
        object: ObjectId,
    ) -> io::Result<Arc<TreeEntries>> {
        let mut trees = self.trees.lock().expect("Git tree cache is available");
        trees
            .entry(object)
            .or_insert_with(|| {
                repository
                    .find_tree(object)
                    .map_err(io::Error::other)
                    .and_then(|tree| decode_tree(&tree))
                    .map(Arc::new)
                    .map_err(|error| error.to_string())
            })
            .clone()
            .map_err(io::Error::other)
    }

    fn entry(&self, path: &[u8]) -> io::Result<Option<TreeEntry>> {
        let mut names = path
            .split(|&byte| byte == b'/')
            .filter(|name| !name.is_empty())
            .peekable();
        self.walk_path(&mut names, |children, name| Ok(children.get(name).copied()))
    }

    fn selected_entry(
        &self,
        root: &Path,
        path: &Path,
        ignore_case: bool,
    ) -> (PathBuf, io::Result<Option<TreeEntry>>) {
        if !ignore_case {
            return (path.to_owned(), self.entry(&path_bytes(path)));
        }
        let mut names = path.iter().peekable();
        let mut actual = PathBuf::new();
        let mut mapped = PathBuf::new();
        let entry = self.walk_path(&mut names, |children, name| {
            actual.push(name);
            mapped.push(name);
            if let Some(&entry) = children.get(name.as_encoded_bytes()) {
                return Ok(Some(entry));
            }
            let Some((spelling, entry)) = case_tree_entry(children, name)? else {
                return Ok(None);
            };
            match FilesystemSnapshot::matches_case_move(
                root,
                &actual,
                &actual.with_file_name(&spelling),
            ) {
                Ok(true) => {
                    mapped.set_file_name(spelling);
                    Ok(Some(entry))
                }
                Ok(false) => Ok(None),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) =>
                {
                    Ok(None)
                }
                Err(error) => Err(error),
            }
        });
        // Keep the mapped parent even when its tree cannot be read. Inventory
        // must still visit that parent to report the gap in the selected scope.
        mapped.extend(names);
        (mapped, entry)
    }

    fn walk_path<I: Iterator>(
        &self,
        names: &mut std::iter::Peekable<I>,
        mut lookup: impl FnMut(&TreeEntries, I::Item) -> io::Result<Option<TreeEntry>>,
    ) -> io::Result<Option<TreeEntry>> {
        if let Some(error) = &self.root_error {
            return Err(io::Error::other(error.clone()));
        }
        let Some(object) = self.tree else {
            return Ok(None);
        };
        let repository = self.repository.to_thread_local();
        let mut entry = TreeEntry::Directory { object };
        while names.peek().is_some() {
            let TreeEntry::Directory { object } = entry else {
                return Ok(None);
            };
            let children = self.tree_entries(&repository, object)?;
            let name = names.next().expect("peeked path component");
            let Some(child) = lookup(&children, name)? else {
                return Ok(None);
            };
            entry = child;
        }
        Ok(Some(entry))
    }
}

fn case_tree_entry(
    children: &TreeEntries,
    name: &OsStr,
) -> io::Result<Option<(PathBuf, TreeEntry)>> {
    let folded = folded_name(name);
    let mut matching = None;
    for (candidate, &entry) in children {
        let Some(spelling) = git_path(candidate)? else {
            continue;
        };
        if folded_name(spelling.as_os_str()) == folded {
            if matching.is_some() {
                return Ok(None);
            }
            matching = Some((spelling, entry));
        }
    }
    Ok(matching)
}

impl Snapshot for GitRevisionSnapshot {
    fn inventory(&self, exclusions: &Exclusions, extensions: &[String]) -> io::Result<Inventory> {
        let mut result = Inventory::default();
        if let Some(error) = &self.root_error {
            result.discovery_errors.push(DiscoveryError::global(error));
            return Ok(result);
        }
        let Some(root) = self.tree else {
            return Ok(result);
        };
        let repository = self.repository.to_thread_local();
        let scopes: Vec<_> = self.scopes.iter().map(|scope| path_bytes(scope)).collect();
        let mut sizes = BTreeMap::new();
        let mut size = |object| {
            *sizes
                .entry(object)
                .or_insert_with(|| blob_size(&repository, object))
        };
        let mut pending = vec![(Vec::new(), root)];
        while let Some((parent, object)) = pending.pop() {
            let children = match self.tree_entries(&repository, object) {
                Ok(children) => children,
                Err(error) => {
                    result
                        .discovery_errors
                        .push(DiscoveryError::at(parent, true, error));
                    continue;
                }
            };
            for (name, &entry) in children.iter() {
                let path = join_git_path(&parent, name);
                let directory = matches!(entry, TreeEntry::Directory { .. });
                if !in_raw_selection(&scopes, &path, directory) {
                    continue;
                }
                if matches!(entry, TreeEntry::Link) {
                    result.excluded.push(Excluded {
                        path: display_path_bytes(&path),
                        reason: "symbolic_link",
                    });
                    continue;
                }
                let native = git_path(&path)?;
                let source = raw_source_extension(&path, extensions);
                let excluded = native.as_deref().map_or_else(
                    || exclusions.includes_raw(&path),
                    |native| exclusions.matches(native),
                );
                if excluded {
                    if directory || source {
                        result.excluded.push(Excluded {
                            path: display_path_bytes(&path),
                            reason: "excluded_path",
                        });
                    }
                    continue;
                }
                result.requires_context_probes |= native.is_none();

                match entry {
                    TreeEntry::Directory { object } => pending.push((path, object)),
                    TreeEntry::Blob { object } if source => match native {
                        Some(native) => result.files.push(blob_entry(&native, size(object))),
                        None => result.unrepresentable.push(UnrepresentableSource {
                            path,
                            size: size(object),
                        }),
                    },
                    _ => {}
                }
            }
        }
        Ok(result)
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
        let raw = path_bytes(&path);
        let entry = self.entry(&raw)?;
        if matches!(
            entry,
            Some(TreeEntry::Directory { .. } | TreeEntry::Blob { .. })
        ) && !raw.is_empty()
            && git_path(&raw)?.is_none()
        {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "historical include path cannot be represented on this host",
            ));
        }
        match entry {
            Some(TreeEntry::Directory { .. }) => Ok(Some(ContextPath::Directory)),
            Some(TreeEntry::Blob { object })
                if extensions.is_empty() || source_extension(&path, extensions) =>
            {
                Ok(Some(ContextPath::File(Box::new(blob_entry(
                    &path,
                    blob_size(&self.repository.to_thread_local(), object),
                )))))
            }
            _ => Ok(None),
        }
    }

    fn read(&self, entry: &SourceEntry) -> io::Result<Vec<u8>> {
        let path = relative_path(&entry.path)?;
        let Some(TreeEntry::Blob { object }) = self.entry(&path_bytes(&path))? else {
            return Err(invalid("source is absent from the Git revision"));
        };
        let repository = self.repository.to_thread_local();
        if blob_size(&repository, object).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("Git blob {object} is missing or unreadable"),
            )
        })? != entry.size
        {
            return Err(invalid("source size does not match the Git revision"));
        }
        let mut blob = repository.find_blob(object).map_err(io::Error::other)?;
        if blob.data.len() as u64 != entry.size {
            return Err(invalid("Git blob byte count does not match inventory"));
        }
        Ok(blob.take_data())
    }
}

fn blob_entry(path: &Path, size: Option<u64>) -> SourceEntry {
    SourceEntry {
        path: path.to_owned(),
        // A missing blob stays in the inventory so readers account for the gap.
        size: size.unwrap_or_default(),
        metadata: None,
    }
}

fn blob_size(repository: &gix::Repository, object: ObjectId) -> Option<u64> {
    let header = repository.try_find_header(object).ok()??;
    (header.kind() == gix::objs::Kind::Blob).then(|| header.size())
}

#[derive(Clone, Copy)]
enum TreeEntry {
    Directory { object: ObjectId },
    Link,
    Submodule,
    Blob { object: ObjectId },
}

fn open_repository(root: &Path) -> io::Result<gix::Repository> {
    let mut permissions = gix::open::Permissions::all();
    permissions.env = gix::open::permissions::Environment::isolated();
    // gix also uses these permissions for the locations of global config files.
    permissions.env.git_prefix = gix::sec::Permission::Allow;
    permissions.env.home = gix::sec::Permission::Allow;
    permissions.env.xdg_config_home = gix::sec::Permission::Allow;
    permissions.config.git_binary = false;
    permissions.config.env = false;
    let options = gix::open::Options::default()
        .config_overrides(["core.useReplaceRefs=false"])
        .clone_without_trust();

    #[cfg(windows)]
    let options = {
        // gix can invoke Git to locate the installation's config on Windows.
        let system_config = std::env::var_os("GIT_CONFIG_SYSTEM")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("PROGRAMDATA").map(|path| PathBuf::from(path).join("Git/config"))
            });
        permissions.config.system = system_config.is_some();
        match system_config {
            Some(path) => options.system_config_path(path),
            None => options,
        }
    };

    options
        .permissions(permissions)
        .discover(root)
        .map_err(io::Error::other)
}

fn resolve_commit<'repo>(
    repository: &'repo gix::Repository,
    revision: &OsStr,
    scope: &[u8],
) -> io::Result<gix::Commit<'repo>> {
    let expression = scoped_revision(revision.as_encoded_bytes(), scope)?;
    repository
        .rev_parse_single(expression.as_bstr())
        .and_then(|id| id.object())
        .and_then(|object| object.peel_to_commit())
        .map_err(|error| {
            io::Error::other(format!(
                "could not resolve Git revision {revision:?} to a commit: {error}"
            ))
        })
}

fn scoped_revision<'a>(revision: &'a [u8], scope: &[u8]) -> io::Result<std::borrow::Cow<'a, [u8]>> {
    // The library resolves ./ and ../ tree and index paths using its opening
    // CWD. Resolve those paths against the scan root without changing process CWD.
    // Keep the literal spelling for revision lookup. The resolved commit's scan
    // scope is reconciled separately.
    if revision.starts_with(b":/") {
        return Ok(revision.into());
    }
    let mut in_braces = false;
    let Some(colon) = revision.iter().enumerate().find_map(|(index, &byte)| {
        match byte {
            b'{' if index > 0 && matches!(revision[index - 1], b'@' | b'^') => in_braces = true,
            b'}' => in_braces = false,
            _ => {}
        }
        (byte == b':' && !in_braces).then_some(index)
    }) else {
        return Ok(revision.into());
    };
    let start = match revision.get(colon + 1..colon + 3) {
        Some([b'0'..=b'3', b':']) if colon == 0 => colon + 3,
        _ => colon + 1,
    };
    let path = &revision[start..];
    if !path.starts_with(b"./") && !path.starts_with(b"../") {
        return Ok(revision.into());
    }
    let mut normalized: Vec<&[u8]> = scope
        .split(|&byte| byte == b'/')
        .filter(|component| !component.is_empty())
        .collect();
    for component in path.split(|&byte| byte == b'/') {
        match component {
            b"" | b"." => {}
            b".." => {
                normalized
                    .pop()
                    .ok_or_else(|| invalid("Git revision path is outside the worktree"))?;
            }
            name => normalized.push(name),
        }
    }
    let mut expression = revision[..start].to_vec();
    expression.extend(normalized.join(&b'/'));
    if !normalized.is_empty() && path.ends_with(b"/") {
        expression.push(b'/');
    }
    Ok(expression.into())
}

fn scoped_tree_id(
    repository: &gix::Repository,
    root: ObjectId,
    scope: &[u8],
) -> io::Result<Option<ObjectId>> {
    if scope.is_empty() {
        return Ok(Some(root));
    }
    let tree = repository.find_tree(root).map_err(io::Error::other)?;
    let names = scope
        .split(|&byte| byte == b'/')
        .map(gix::bstr::BString::from);
    match tree.lookup_entry(names).map_err(io::Error::other)? {
        Some(entry) if entry.mode().is_tree() => Ok(Some(entry.oid().to_owned())),
        _ => Ok(None),
    }
}

fn join_git_path(parent: &[u8], name: &[u8]) -> Vec<u8> {
    if parent.is_empty() {
        name.to_vec()
    } else {
        [parent, b"/", name].concat()
    }
}

fn decode_tree(tree: &gix::Tree<'_>) -> io::Result<TreeEntries> {
    let mut children = TreeEntries::new();
    for entry in tree.iter() {
        let entry = entry.map_err(io::Error::other)?;
        let name: &[u8] = entry.filename();
        if matches!(name, b"" | b"." | b"..") || name.contains(&b'/') {
            return Err(invalid("invalid component in Git tree"));
        }
        let object = entry.oid().to_owned();
        let entry = match entry.mode().kind() {
            EntryKind::Tree => TreeEntry::Directory { object },
            EntryKind::Link => TreeEntry::Link,
            EntryKind::Commit => TreeEntry::Submodule,
            EntryKind::Blob | EntryKind::BlobExecutable => TreeEntry::Blob { object },
        };
        if children.insert(name.to_vec(), entry).is_some() {
            return Err(invalid("duplicate path in Git tree"));
        }
    }
    Ok(children)
}

fn visit_sparse_tree(
    repository: &gix::Repository,
    root: ObjectId,
    prefix: &[u8],
    warnings: &mut Vec<DiscoveryError>,
    mut visit: impl FnMut(&[u8], TreeEntry) -> io::Result<()>,
) {
    let mut pending = vec![(prefix.to_vec(), root)];
    while let Some((parent, object)) = pending.pop() {
        let children = repository
            .find_tree(object)
            .map_err(io::Error::other)
            .and_then(|tree| decode_tree(&tree));
        let children = match children {
            Ok(children) => children,
            Err(error) => {
                warnings.push(DiscoveryError::at(parent, true, error));
                continue;
            }
        };
        for (name, entry) in children {
            let path = join_git_path(&parent, &name);
            let directory = matches!(entry, TreeEntry::Directory { .. });
            if let Err(error) = visit(&path, entry) {
                warnings.push(DiscoveryError::at(path, directory, error));
            } else if let TreeEntry::Directory { object } = entry {
                pending.push((path, object));
            }
        }
    }
}

fn worktree_paths(
    repository: &gix::Repository,
    worktree: &FilesystemSnapshot,
    checkout: &Path,
    scope: &Path,
    ignore_case: bool,
) -> (BTreeSet<PathBuf>, Vec<DiscoveryError>) {
    use gix::index::entry::Mode;

    let mut warnings = Vec::new();
    let index = repository.index_or_empty();
    let empty_index;
    let index: &gix::index::State = match &index {
        Ok(index) => index,
        Err(error) => {
            warnings.push(DiscoveryError::global(format!(
                "could not read Git index: {error}"
            )));
            // Disk discovery can still apply the available ignore rules.
            empty_index = gix::index::State::new(repository.object_hash());
            &empty_index
        }
    };
    let root = checkout.join(scope);
    let scope_bytes = path_bytes(scope);
    let mut checked_spellings = BTreeMap::new();
    let mut listed = BTreeSet::new();
    let mut gitlinks = BTreeSet::new();
    for entry in index.entries() {
        let path: &[u8] = entry.path(index);
        let path = path.strip_suffix(b"/").unwrap_or(path);
        let path = if ignore_case {
            match reconcile_index_scope(path, checkout, scope, &scope_bytes, &mut checked_spellings)
            {
                Ok(path) => path,
                Err(error) => {
                    warnings.push(DiscoveryError::global(error));
                    continue;
                }
            }
        } else {
            path.into()
        };
        let path = path.as_ref();
        if entry.mode == Mode::COMMIT && path_below(&scope_bytes, path).is_some() {
            return (BTreeSet::new(), Vec::new());
        }
        if entry.mode == Mode::DIR {
            // A sparse index entry stands for a subtree of tracked files.
            let (subscope, prefix) = match path_below(path, &scope_bytes) {
                Some(prefix) => (&[][..], prefix),
                None => match path_below(&scope_bytes, path) {
                    Some(subscope) => (subscope, &[][..]),
                    None => continue,
                },
            };
            match scoped_tree_id(repository, entry.id, subscope) {
                Ok(Some(tree)) => {
                    visit_sparse_tree(repository, tree, prefix, &mut warnings, |path, entry| {
                        if let Some(path) = git_path(path)? {
                            match entry {
                                TreeEntry::Directory { .. } => {}
                                TreeEntry::Submodule => {
                                    gitlinks.insert(path);
                                }
                                TreeEntry::Link | TreeEntry::Blob { .. } => {
                                    listed.insert(path);
                                }
                            }
                        }
                        Ok(())
                    })
                }
                Ok(None) => {}
                Err(error) => warnings.push(DiscoveryError::at(prefix.to_vec(), true, error)),
            }
        } else if let Some(relative) = path_below(path, &scope_bytes) {
            if !relative.is_empty() {
                match git_path(relative) {
                    Ok(Some(path)) if entry.mode == Mode::COMMIT => {
                        gitlinks.insert(path);
                    }
                    Ok(Some(path)) => {
                        listed.insert(path);
                    }
                    Ok(None) => {}
                    Err(error) => warnings.push(DiscoveryError::global(error)),
                }
            }
        }
    }

    let mut gitlink_aliases: BTreeMap<_, Vec<_>> = BTreeMap::new();
    if ignore_case {
        for path in &gitlinks {
            gitlink_aliases
                .entry(folded_path(path))
                .or_default()
                .push(path);
        }
    }
    let exclude_stack = || repository.excludes(index, None, Default::default());
    let mut excludes = match exclude_stack() {
        Ok(excludes) => excludes,
        Err(error) => {
            warnings.push(DiscoveryError::global(error));
            return (listed, warnings);
        }
    };
    let mut pending = vec![PathBuf::new()];
    while let Some(directory) = pending.pop() {
        let children = match worktree.unlinked_metadata(&directory) {
            Ok(Some(metadata)) if metadata.is_dir() => fs::read_dir(root.join(&directory)),
            Ok(_) => continue,
            Err(error) => Err(error),
        };
        let children = match children {
            Ok(children) => children,
            Err(error) => {
                warnings.push(DiscoveryError::at(path_bytes(&directory), true, error));
                continue;
            }
        };
        for child in children {
            let child = match child {
                Ok(child) => child,
                Err(error) => {
                    warnings.push(DiscoveryError::at(path_bytes(&directory), true, error));
                    continue;
                }
            };
            let name = child.file_name();
            if name == ".git" || (ignore_case && name.eq_ignore_ascii_case(".git")) {
                continue;
            }
            let path = directory.join(name);
            match is_gitlink(&root, &path, &gitlinks, &gitlink_aliases) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(error) => {
                    warnings.push(DiscoveryError::at(path_bytes(&path), true, error));
                    continue;
                }
            }
            let metadata = match child.metadata() {
                Ok(metadata) => metadata,
                Err(error) => {
                    warnings.push(DiscoveryError::at(path_bytes(&path), true, error));
                    continue;
                }
            };
            let is_dir = metadata.is_dir() && !is_link(&metadata);
            let mode = if is_dir { Mode::DIR } else { Mode::FILE };
            match excludes.at_path(scope.join(&path), Some(mode)) {
                Ok(platform) if platform.is_excluded() => continue,
                Ok(_) => {}
                Err(error) => {
                    warnings.push(DiscoveryError::at(path_bytes(&path), is_dir, error));
                    // A failed ignore-file load can leave the cache midway
                    // through a directory transition. Resume with a fresh stack.
                    match exclude_stack() {
                        Ok(fresh) => excludes = fresh,
                        Err(error) => {
                            warnings.push(DiscoveryError::global(error));
                            return (listed, warnings);
                        }
                    }
                    continue;
                }
            }
            if is_dir {
                match fs::symlink_metadata(child.path().join(".git")) {
                    Ok(_) => continue,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => pending.push(path),
                    Err(error) => warnings.push(DiscoveryError::at(path_bytes(&path), true, error)),
                }
            } else {
                listed.insert(path);
            }
        }
    }
    (listed, warnings)
}

fn reconcile_index_scope<'a>(
    path: &'a [u8],
    checkout: &Path,
    scope: &Path,
    scope_bytes: &[u8],
    checked: &mut BTreeMap<PathBuf, bool>,
) -> io::Result<std::borrow::Cow<'a, [u8]>> {
    if path_below(path, scope_bytes).is_some() || path_below(scope_bytes, path).is_some() {
        return Ok(path.into());
    }
    let Some(native) = git_path(path)? else {
        return Ok(path.into());
    };
    let mut indexed_prefix = PathBuf::new();
    let mut actual_prefix = PathBuf::new();
    for (indexed, actual) in native.iter().zip(scope.iter()) {
        if folded_name(indexed) != folded_name(actual) {
            return Ok(path.into());
        }
        indexed_prefix.push(indexed);
        actual_prefix.push(actual);
    }
    let matches = match checked.get(&indexed_prefix) {
        Some(&matches) => matches,
        None => {
            let matches =
                FilesystemSnapshot::matches_case_move(checkout, &actual_prefix, &indexed_prefix)?;
            checked.insert(indexed_prefix.clone(), matches);
            matches
        }
    };
    if matches {
        let suffix = &path[path_bytes(&indexed_prefix).len()..];
        Ok([path_bytes(&actual_prefix).as_slice(), suffix]
            .concat()
            .into())
    } else {
        Ok(path.into())
    }
}

fn is_gitlink(
    root: &Path,
    path: &Path,
    gitlinks: &BTreeSet<PathBuf>,
    aliases: &BTreeMap<Vec<u8>, Vec<&PathBuf>>,
) -> io::Result<bool> {
    if gitlinks.contains(path) {
        return Ok(true);
    }
    if !aliases.is_empty() {
        if let Some(candidates) = aliases.get(&folded_path(path)) {
            for indexed in candidates {
                if FilesystemSnapshot::matches_case_move(root, path, indexed)? {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

fn git_path(bytes: &[u8]) -> io::Result<Option<PathBuf>> {
    let components = bytes.split(|&byte| byte == b'/');
    if components
        .clone()
        .any(|component| matches!(component, b"" | b"." | b".."))
    {
        return Err(invalid("invalid component in Git path"));
    }
    let mut path = PathBuf::new();
    for component in components {
        #[cfg(unix)]
        let name = {
            use std::os::unix::ffi::OsStrExt;
            OsStr::from_bytes(component)
        };
        #[cfg(not(unix))]
        let name = {
            let Some(name) = windows_git_name(component) else {
                return Ok(None);
            };
            OsStr::new(name)
        };
        path.push(name);
    }
    Ok(Some(path))
}

#[cfg(any(not(unix), test))]
fn windows_git_name(component: &[u8]) -> Option<&str> {
    let name = std::str::from_utf8(component).ok()?;
    if name.ends_with([' ', '.'])
        || component.iter().any(|byte| {
            matches!(
                byte,
                0..=31 | b'\\' | b':' | b'<' | b'>' | b'"' | b'|' | b'?' | b'*'
            )
        })
    {
        return None;
    }
    let stem = name
        .split('.')
        .next()?
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let numbered_device = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|number| {
            matches!(
                number,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    if numbered_device
        || matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
    {
        return None;
    }
    Some(name)
}

fn raw_source_extension(path: &[u8], extensions: &[String]) -> bool {
    let file = path
        .rsplit(|&byte| byte == b'/')
        .next()
        .expect("a file name");
    file.iter()
        .rposition(|&byte| byte == b'.')
        .filter(|&dot| dot > 0)
        .is_some_and(|dot| {
            extensions
                .iter()
                .any(|ext| file[dot + 1..].eq_ignore_ascii_case(ext.as_bytes()))
        })
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::{windows_git_name, GitRevisionSnapshot, ObjectId};
    use crate::config::{Overrides, Settings};
    use crate::engine::{scan, ScanOptions};
    use crate::frontend::preprocess::{Context, CoverageReason, Limits, Preprocessor};
    use crate::source::{Exclusions, Snapshot};
    use gix::object::tree::EntryKind;
    use std::path::{Path, PathBuf};

    #[test]
    fn windows_git_names_preserve_only_representable_components() {
        for name in [
            &b"raw\xff.cpp"[..],
            b"a:b.cpp",
            b"a\\b.cpp",
            b"foo?.cpp",
            b"foo.cpp.",
            b"nul.cpp",
            "LPT¹.cpp".as_bytes(),
        ] {
            assert_eq!(windows_git_name(name), None, "{name:?}");
        }
        for name in ["case Λ.cpp", "com10.cpp", "nul_.cpp"] {
            assert_eq!(windows_git_name(name.as_bytes()), Some(name));
        }
    }

    fn tree(repository: &gix::Repository, children: &[(&[u8], EntryKind, ObjectId)]) -> ObjectId {
        let mut entries = children
            .iter()
            .map(|&(name, kind, oid)| gix::objs::tree::Entry {
                mode: kind.into(),
                filename: gix::bstr::BString::from(name),
                oid,
            })
            .collect::<Vec<_>>();
        entries.sort();
        repository
            .write_object(gix::objs::Tree { entries })
            .unwrap()
            .detach()
    }

    #[test]
    fn historical_paths_follow_selection_exclusions_and_byte_accounting() {
        let dir = tempfile::TempDir::new().unwrap();
        let repository = gix::init(dir.path()).unwrap();
        let object = repository.write_blob([b' '; 42]).unwrap().detach();
        let children = tree(
            &repository,
            &[
                (b"raw\xff.cpp", EntryKind::Blob, object),
                (b"asset\xff.txt", EntryKind::Blob, object),
            ],
        );
        let root = tree(
            &repository,
            &[
                (b"legacy", EntryKind::Tree, children),
                (b"legacy-other", EntryKind::Tree, children),
                (b"excluded", EntryKind::Tree, children),
            ],
        );
        let snapshot = GitRevisionSnapshot {
            repository: repository.into_sync(),
            revision: String::new(),
            tree: Some(root),
            root_error: None,
            trees: Default::default(),
            scopes: ["legacy", "excluded"].map(PathBuf::from).into(),
        };
        let settings = Settings::new(
            "",
            "excluded/**",
            Overrides {
                only: vec!["bug.branch-clone".into()],
                ..Overrides::default()
            },
        )
        .unwrap();
        let report = scan(
            &snapshot,
            &settings,
            ScanOptions {
                workers: 1,
                partial_selection: true,
            },
        );
        assert_eq!(report.coverage.eligible_files, 1);
        assert_eq!(report.coverage.eligible_bytes, 42);
        assert_eq!(report.coverage.excluded[0].path, "excluded");
        #[cfg(unix)]
        {
            assert_eq!(report.summary.exit_code, 0);
            assert_eq!(report.coverage.analyzed_files, 1);
        }
        #[cfg(not(unix))]
        {
            assert_eq!(report.summary.exit_code, 0);
            assert_eq!(report.coverage.skipped_files, 1);
            assert_eq!(report.coverage.skipped_bytes, 42);
            assert_eq!(report.coverage.issues[0].path, "legacy/raw%FF.cpp");
            assert_eq!(report.coverage.issues[0].reason, "unsupported_git_path");
        }
    }

    #[test]
    fn unavailable_include_is_reported_before_testing_a_later_root() {
        let caller = "#include <api.hpp>\n";
        let entry = PathBuf::from("caller.cpp");
        let dir = tempfile::TempDir::new().unwrap();
        let repository = gix::init(dir.path()).unwrap();
        let caller_blob = repository.write_blob(caller).unwrap().detach();
        let header = repository.write_blob("#define FOUND\n").unwrap().detach();
        let fallback = tree(&repository, &[(b"api.hpp", EntryKind::Blob, header)]);
        let root = tree(
            &repository,
            &[
                (b"caller.cpp", EntryKind::Blob, caller_blob),
                (b"legacy", EntryKind::Tree, repository.object_hash().null()),
                (b"fallback", EntryKind::Tree, fallback),
            ],
        );
        let snapshot = GitRevisionSnapshot {
            repository: repository.into_sync(),
            revision: String::new(),
            tree: Some(root),
            root_error: None,
            trees: Default::default(),
            scopes: [entry.clone()].into(),
        };
        let exclusions = Exclusions::default();
        let extensions = ["hpp".to_owned(), "cpp".to_owned()];
        let inventory = snapshot.inventory(&exclusions, &extensions).unwrap();
        assert!(inventory.unrepresentable.is_empty());
        assert!(inventory.discovery_errors.is_empty());
        let context = Context::new(&["legacy".into(), "fallback".into()], &[]).unwrap();
        let unit = Preprocessor::new(&snapshot, &inventory)
            .with_context_paths(&exclusions, &extensions)
            .run_with_entry(&entry, &context, Limits::default(), caller);
        let gap = unit.coverage_gap().unwrap();
        assert_eq!(gap.reason, CoverageReason::ReadFailed);
        assert_eq!(gap.at.path.as_ref(), Path::new("caller.cpp"));
        assert_eq!(&caller[gap.at.bytes.clone()], "<api.hpp>");
    }
}
