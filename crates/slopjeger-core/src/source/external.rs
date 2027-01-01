use super::{
    relative_path, ContextPath, Exclusions, FilesystemSnapshot, Inventory, Snapshot, SourceEntry,
};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

// This component cannot occur in an include spelling. It identifies a mount
// in origins and comparison records without embedding host paths in identities.
const EXTERNAL: &str = "@external:";

pub(crate) fn external_header_root(index: usize) -> PathBuf {
    Path::new(EXTERNAL).join(index.to_string())
}

pub(crate) fn is_external_header_path(path: &Path) -> bool {
    path.starts_with(EXTERNAL)
}

/// Map a report path to its configured external root and header spelling.
pub fn external_header_location(path: &str) -> Option<(usize, &str)> {
    let (index, header) = path.strip_prefix("@external:/")?.split_once('/')?;
    Some((index.parse().ok()?, header))
}

pub(crate) struct ExternalHeaders<'a> {
    paths: &'a [PathBuf],
    mounts: Vec<OnceLock<io::Result<FilesystemSnapshot>>>,
    shared_bytes: Option<Mutex<BTreeMap<PathBuf, Vec<u8>>>>,
}

impl<'a> ExternalHeaders<'a> {
    pub(crate) fn new(paths: &'a [PathBuf]) -> Self {
        Self {
            paths,
            mounts: (0..paths.len()).map(|_| OnceLock::new()).collect(),
            shared_bytes: None,
        }
    }

    pub(crate) fn shared(paths: &'a [PathBuf]) -> Self {
        Self {
            shared_bytes: Some(Mutex::default()),
            ..Self::new(paths)
        }
    }

    fn open(&self, path: &Path) -> io::Result<Option<(&FilesystemSnapshot, PathBuf)>> {
        let mount_path = path.strip_prefix(EXTERNAL).map_err(io::Error::other)?;
        let mut parts = mount_path.components();
        let Some(index) = parts
            .next()
            .and_then(|part| part.as_os_str().to_str())
            .and_then(|part| part.parse::<usize>().ok())
        else {
            return Ok(None);
        };
        let Some(mount) = self.mounts.get(index) else {
            return Ok(None);
        };
        let snapshot = match mount.get_or_init(|| FilesystemSnapshot::new(&self.paths[index])) {
            Ok(snapshot) => snapshot,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io::Error::new(error.kind(), error.to_string())),
        };
        Ok(Some((snapshot, relative_path(parts.as_path())?)))
    }
}

pub(crate) struct AnalysisInputs<'a> {
    pub(crate) source: &'a dyn Snapshot,
    pub(crate) headers: &'a ExternalHeaders<'a>,
    pub(crate) entry_paths: Option<&'a Exclusions>,
}

impl Snapshot for AnalysisInputs<'_> {
    fn inventory(&self, exclusions: &Exclusions, extensions: &[String]) -> io::Result<Inventory> {
        let inventory = self
            .source
            .inventory_selected(exclusions, extensions, self.entry_paths)?;
        if inventory
            .files
            .iter()
            .any(|entry| self.is_mount_path(&entry.path))
        {
            return Err(io::Error::other(
                "@external: is reserved when external include paths are configured",
            ));
        }
        Ok(inventory)
    }

    fn is_mount_path(&self, path: &Path) -> bool {
        !self.headers.paths.is_empty() && is_external_header_path(path)
    }

    fn requires_context_probes(&self) -> bool {
        self.entry_paths.is_some()
            || !self.headers.paths.is_empty()
            || self.source.requires_context_probes()
    }

    fn context_path(
        &self,
        path: &Path,
        exclusions: &Exclusions,
        extensions: &[String],
    ) -> io::Result<Option<ContextPath>> {
        if !self.is_mount_path(path) {
            return self.source.context_path(path, exclusions, extensions);
        }
        if exclusions.includes(path) {
            return Ok(None);
        }
        if path == Path::new(EXTERNAL) {
            return Ok(Some(ContextPath::Directory));
        }
        let Some((snapshot, relative)) = self.headers.open(path)? else {
            return Ok(None);
        };
        // Compiler and standard-library includes can have no extension.
        let mut result = snapshot.context_path(&relative, &Exclusions::default(), &[])?;
        if let Some(ContextPath::File(entry)) = &mut result {
            entry.path = path.to_owned();
        }
        Ok(result)
    }

    fn read(&self, entry: &SourceEntry) -> io::Result<Vec<u8>> {
        if !self.is_mount_path(&entry.path) {
            return self.source.read(entry);
        }
        let read = || {
            let Some((snapshot, path)) = self.headers.open(&entry.path)? else {
                return Err(io::Error::other("external header is unavailable"));
            };
            snapshot.read(&SourceEntry {
                path,
                ..entry.clone()
            })
        };
        let Some(shared) = &self.headers.shared_bytes else {
            return read();
        };
        let mut shared = shared.lock().unwrap();
        if let Some(bytes) = shared.get(&entry.path) {
            return Ok(bytes.clone());
        }
        let source = read()?;
        shared.insert(entry.path.clone(), source.clone());
        Ok(source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::MemorySnapshot;
    use std::fs;

    #[test]
    fn only_shared_external_headers_retain_bytes_across_reads() {
        let sdk = tempfile::TempDir::new().unwrap();
        let file = sdk.path().join("api.hpp");
        let roots = [sdk.path().to_owned()];
        let source = MemorySnapshot::default();
        let path = external_header_root(0).join("api.hpp");
        for (headers, expected) in [
            (ExternalHeaders::new(&roots), b"int y;"),
            (ExternalHeaders::shared(&roots), b"int x;"),
        ] {
            let inputs = AnalysisInputs {
                source: &source,
                headers: &headers,
                entry_paths: None,
            };
            fs::write(&file, b"int x;").unwrap();
            let read = || {
                let Some(ContextPath::File(entry)) = inputs
                    .context_path(&path, &Exclusions::default(), &[])
                    .unwrap()
                else {
                    panic!("missing mounted header");
                };
                inputs.read(&entry).unwrap()
            };
            assert_eq!(read(), b"int x;");
            fs::write(&file, b"int y;").unwrap();
            assert_eq!(read(), expected);
        }
    }
}
