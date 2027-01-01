mod exclusions;
mod external;
mod filesystem;
mod git;

pub use exclusions::Exclusions;
pub use external::external_header_location;
pub(crate) use external::{
    external_header_root, is_external_header_path, AnalysisInputs, ExternalHeaders,
};
pub use filesystem::FilesystemSnapshot;
pub use git::{GitRevisionSnapshot, GitSnapshots};

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::io;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct SourceRange {
    pub start_byte: usize,
    pub end_byte: usize,
    pub start: Position,
    pub end: Position,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Position {
    pub line: usize,
    pub column: usize,
    #[serde(skip)]
    preceding_bom: bool,
}

impl Position {
    pub fn column_without_bom(&self) -> usize {
        self.column - usize::from(self.preceding_bom)
    }
}

pub(crate) struct Coordinates {
    lines: Vec<usize>,
    utf8_extra: Vec<usize>,
    has_bom: bool,
}

impl Coordinates {
    pub(crate) fn new(text: &str) -> Self {
        let mut lines = vec![0];
        let mut utf8_extra = Vec::new();
        let bytes = text.as_bytes();
        for (index, &byte) in bytes.iter().enumerate() {
            if byte == b'\n' {
                lines.push(index + 1);
            } else if byte & 0xc0 == 0x80 || (byte == b'\r' && bytes.get(index + 1) == Some(&b'\n'))
            {
                utf8_extra.push(index);
            }
        }
        Self {
            lines,
            utf8_extra,
            has_bom: text.starts_with('\u{feff}'),
        }
    }

    pub(crate) fn position(&self, byte: usize) -> Position {
        let line = self.lines.partition_point(|&start| start <= byte);
        let start = self.lines[line - 1];
        let extra = self.utf8_extra.partition_point(|&index| index < byte)
            - self.utf8_extra.partition_point(|&index| index < start);
        Position {
            line,
            column: byte - start - extra + 1,
            preceding_bom: self.has_bom && line == 1 && byte >= 3,
        }
    }

    pub(crate) fn range(&self, bytes: Range<usize>) -> SourceRange {
        SourceRange {
            start_byte: bytes.start,
            end_byte: bytes.end,
            start: self.position(bytes.start),
            end: self.position(bytes.end),
        }
    }
}

/// A report path has forward slashes. Percent escapes distinguish invalid path
/// units from names containing a literal percent sign.
pub fn display_path(path: &Path) -> String {
    path.iter()
        .map(display_component)
        .collect::<Vec<_>>()
        .join("/")
}

fn display_component(name: &OsStr) -> String {
    if let Some(text) = name.to_str() {
        return text.replace('%', "%25").replace('\\', "%5C");
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        display_path_bytes(name.as_bytes())
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        char::decode_utf16(name.encode_wide())
            .map(|unit| match unit {
                Ok('%') => "%25".into(),
                Ok(ch) => ch.to_string(),
                Err(error) => format!("%u{:04X}", error.unpaired_surrogate()),
            })
            .collect()
    }
    #[cfg(not(any(unix, windows)))]
    name.to_string_lossy().into_owned()
}

pub(crate) fn display_path_bytes(path: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut escaped = String::new();
    for chunk in path.utf8_chunks() {
        escaped.push_str(&chunk.valid().replace('%', "%25").replace('\\', "%5C"));
        for byte in chunk.invalid() {
            write!(escaped, "%{byte:02X}").unwrap();
        }
    }
    escaped
}

fn path_bytes(path: &Path) -> Vec<u8> {
    let parts: Vec<_> = path.iter().map(OsStr::as_encoded_bytes).collect();
    parts.join(&b'/')
}

pub(crate) fn relative_path(path: &Path) -> io::Result<PathBuf> {
    let mut relative = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(segment) => relative.push(segment),
            _ => {
                return Err(io::Error::other(format!(
                    "path must stay inside the scan root: {}",
                    path.display()
                )))
            }
        }
    }
    Ok(relative)
}

pub(crate) fn source_extension(path: &Path, extensions: &[String]) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| {
            extensions
                .iter()
                .any(|choice| choice.eq_ignore_ascii_case(extension))
        })
}

fn in_selection(scopes: &BTreeSet<PathBuf>, path: &Path) -> bool {
    scopes.is_empty()
        || scopes
            .iter()
            .any(|scope| scope.starts_with(path) || path.starts_with(scope))
}

fn path_below<'a>(path: &'a [u8], parent: &[u8]) -> Option<&'a [u8]> {
    if parent.is_empty() {
        Some(path)
    } else if path == parent {
        Some(&[])
    } else {
        path.strip_prefix(parent)?.strip_prefix(b"/")
    }
}

fn in_raw_selection(scopes: &[Vec<u8>], path: &[u8], subtree: bool) -> bool {
    scopes.is_empty()
        || scopes.iter().any(|scope| {
            path_below(path, scope).is_some() || (subtree && path_below(scope, path).is_some())
        })
}

#[derive(Debug, Clone)]
pub struct SourceEntry {
    pub path: PathBuf,
    pub size: u64,
    metadata: Option<std::fs::Metadata>,
}

#[derive(Debug, Serialize)]
pub struct Excluded {
    pub path: String,
    pub reason: &'static str,
}

#[derive(Debug, Default)]
pub struct Inventory {
    pub files: Vec<SourceEntry>,
    pub excluded: Vec<Excluded>,
    pub unrepresentable: Vec<UnrepresentableSource>,
    pub discovery_errors: Vec<DiscoveryError>,
    /// Include lookup needs provider probes for paths missing from this inventory.
    pub requires_context_probes: bool,
}

impl Inventory {
    fn retain_entries(&mut self, paths: &Exclusions) {
        self.files.retain(|entry| paths.includes(&entry.path));
        self.unrepresentable
            .retain(|entry| paths.includes_raw(&entry.path));
        self.discovery_errors.retain(|error| {
            error.path.as_ref().is_none_or(|path| {
                if error.subtree {
                    paths.could_include_subtree(path)
                } else {
                    paths.includes_raw(path)
                }
            })
        });
    }
}

/// An area where the provider could not determine all eligible source paths.
#[derive(Clone, Debug)]
pub struct DiscoveryError {
    /// Root-relative path bytes with forward slashes. None denotes the whole scope.
    pub path: Option<Vec<u8>>,
    pub subtree: bool,
    pub message: String,
}

impl DiscoveryError {
    fn at(path: Vec<u8>, subtree: bool, error: impl std::fmt::Display) -> Self {
        let shown = display_path_bytes(&path);
        let shown = if shown.is_empty() { "." } else { &shown };
        Self {
            path: Some(path),
            subtree,
            message: format!("{shown}: {error}"),
        }
    }

    fn global(error: impl std::fmt::Display) -> Self {
        Self {
            path: None,
            subtree: true,
            message: error.to_string(),
        }
    }

    fn in_scope(&self, scopes: &[Vec<u8>], exclusions: &Exclusions) -> bool {
        self.path.as_ref().is_none_or(|path| {
            !exclusions.includes_raw(path) && in_raw_selection(scopes, path, self.subtree)
        })
    }

    fn affects(&self, path: &[u8]) -> bool {
        self.path
            .as_ref()
            .is_none_or(|area| path == area || (self.subtree && path_below(path, area).is_some()))
    }
}

/// An eligible source path that cannot be represented on the host.
#[derive(Clone, Debug)]
pub struct UnrepresentableSource {
    /// Original root-relative Git path, with forward slash separators.
    pub path: Vec<u8>,
    pub size: Option<u64>,
}

/// A path that may supply include context outside the primary selection.
pub enum ContextPath {
    Directory,
    File(Box<SourceEntry>),
}

/// Providers share root-relative paths, inventory policies and byte
/// budgets. Implementations must keep reads within the snapshot namespace.
pub trait Snapshot: Sync {
    fn inventory(&self, exclusions: &Exclusions, extensions: &[String]) -> io::Result<Inventory>;
    /// Filter standalone entries while leaving include probes in the full namespace.
    fn inventory_selected(
        &self,
        exclusions: &Exclusions,
        extensions: &[String],
        paths: Option<&Exclusions>,
    ) -> io::Result<Inventory> {
        let mut inventory = self.inventory(exclusions, extensions)?;
        if let Some(paths) = paths {
            inventory.retain_entries(paths);
        }
        Ok(inventory)
    }
    /// Whether a path belongs to the external mount namespace of this snapshot.
    fn is_mount_path(&self, _path: &Path) -> bool {
        false
    }
    /// Whether includes need provider probes even in a project-wide scan.
    fn requires_context_probes(&self) -> bool {
        false
    }
    /// Probe a root-relative include path. An empty extension list permits any
    /// regular file in implementations that can look up paths directly.
    fn context_path(
        &self,
        path: &Path,
        exclusions: &Exclusions,
        extensions: &[String],
    ) -> io::Result<Option<ContextPath>> {
        let path = relative_path(path)?;
        for entry in self.inventory(exclusions, extensions)?.files {
            if entry.path == path {
                return Ok(Some(ContextPath::File(Box::new(entry))));
            }
            if entry.path.starts_with(&path) {
                return Ok(Some(ContextPath::Directory));
            }
        }
        Ok(None)
    }
    fn read(&self, entry: &SourceEntry) -> io::Result<Vec<u8>>;
}

#[derive(Debug, Default)]
pub struct MemorySnapshot {
    files: BTreeMap<PathBuf, Vec<u8>>,
}

impl MemorySnapshot {
    pub fn new(files: impl IntoIterator<Item = (PathBuf, Vec<u8>)>) -> io::Result<Self> {
        let mut result = Self::default();
        for (path, bytes) in files {
            let path = relative_path(&path)?;
            if path.as_os_str().is_empty() || result.files.insert(path, bytes).is_some() {
                return Err(io::Error::other("empty or duplicate snapshot path"));
            }
        }
        for path in result.files.keys() {
            if path
                .ancestors()
                .skip(1)
                .any(|parent| result.files.contains_key(parent))
            {
                return Err(io::Error::other("snapshot path is both file and directory"));
            }
        }
        Ok(result)
    }
}

impl Snapshot for MemorySnapshot {
    fn inventory(&self, exclusions: &Exclusions, extensions: &[String]) -> io::Result<Inventory> {
        let mut result = Inventory::default();
        let mut excluded = BTreeMap::new();
        for (path, bytes) in &self.files {
            if let Some(path) = exclusions.first_excluded(path) {
                if !self.files.contains_key(&path) || source_extension(&path, extensions) {
                    excluded.insert(display_path(&path), "excluded_path");
                }
            } else if source_extension(path, extensions) {
                result.files.push(SourceEntry {
                    path: path.clone(),
                    size: bytes.len() as u64,
                    metadata: None,
                });
            }
        }
        result.excluded.extend(
            excluded
                .into_iter()
                .map(|(path, reason)| Excluded { path, reason }),
        );
        Ok(result)
    }

    fn read(&self, entry: &SourceEntry) -> io::Result<Vec<u8>> {
        self.files
            .get(&entry.path)
            .cloned()
            .ok_or_else(|| io::Error::other("file is absent from the snapshot"))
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
        if let Some(bytes) = self.files.get(&path) {
            return Ok(
                (extensions.is_empty() || source_extension(&path, extensions)).then(|| {
                    ContextPath::File(Box::new(SourceEntry {
                        path,
                        size: bytes.len() as u64,
                        metadata: None,
                    }))
                }),
            );
        }
        Ok(self
            .files
            .range(path.clone()..)
            .next()
            .is_some_and(|(entry, _)| entry.starts_with(&path))
            .then_some(ContextPath::Directory))
    }
}
