mod exclusions;
mod filesystem;

pub use exclusions::Exclusions;
pub use filesystem::FilesystemSnapshot;

use serde::Serialize;
use std::collections::BTreeMap;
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
}

pub(crate) struct Coordinates {
    lines: Vec<usize>,
    utf8_extra: Vec<usize>,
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
        Self { lines, utf8_extra }
    }

    pub(crate) fn position(&self, byte: usize) -> Position {
        let line = self.lines.partition_point(|&start| start <= byte);
        let start = self.lines[line - 1];
        let extra = self.utf8_extra.partition_point(|&index| index < byte)
            - self.utf8_extra.partition_point(|&index| index < start);
        Position {
            line,
            column: byte - start - extra + 1,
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
        use std::fmt::Write as _;
        use std::os::unix::ffi::OsStrExt;
        let mut escaped = String::new();
        for chunk in name.as_bytes().utf8_chunks() {
            escaped.push_str(&chunk.valid().replace('%', "%25").replace('\\', "%5C"));
            for byte in chunk.invalid() {
                write!(escaped, "%{byte:02X}").unwrap();
            }
        }
        escaped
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
}

/// A path that may supply include context outside the primary selection.
pub enum ContextPath {
    Directory,
    File(Box<SourceEntry>),
}

/// The two providers share root-relative paths, inventory policies and byte
/// budgets. Implementations must keep reads within the snapshot namespace.
pub trait Snapshot: Sync {
    fn inventory(&self, exclusions: &Exclusions, extensions: &[String]) -> io::Result<Inventory>;
    /// Probe a root-relative include path under the scan's source policies.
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
}
