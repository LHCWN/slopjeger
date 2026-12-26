// Adapted from Pathologist, copyright (c) 2024 trace contributors.
// See LICENSE-Pathologist and THIRD_PARTY.md.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Maps output byte offsets back to original source locations.
///
/// File paths are interned in a private table; entries store the index so
/// per-token recording stays allocation-free and cache-friendly.
#[derive(Debug, Clone, Default)]
pub struct LineMap {
    /// Interned origin paths; entry `file` indexes into this vec.
    files: Vec<PathBuf>,
    /// Interned macro names; entry `expansion_macro` indexes into this vec.
    macros: Vec<String>,
    macro_indices: HashMap<String, u32>,
    entries: Vec<LineMapEntry>,
}

impl PartialEq for LineMap {
    fn eq(&self, other: &Self) -> bool {
        self.files == other.files && self.macros == other.macros && self.entries == other.entries
    }
}
impl Eq for LineMap {}

/// One mapping: byte offset in preprocessed output → original location.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineMapEntry {
    /// Stable fingerprint of the full macro expansion/substitution chain.
    /// Zero denotes source text without macro provenance.
    pub expansion_id: u64,
    pub output_offset: u32,
    pub file: u32,
    pub line: u32,
    pub col: u32,
    /// Invocation location for a token whose primary location is its spelling
    /// in a macro replacement list. `u32::MAX` means no expansion location.
    pub expansion_file: u32,
    pub expansion_line: u32,
    pub expansion_col: u32,
    /// Interned macro name for the outermost macro invocation. `u32::MAX` means none.
    pub expansion_macro: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapError {
    UnknownFile,
    UnknownMacro,
    UnorderedOffset,
}

/// Append entries in nondecreasing offset order using IDs interned in this map.
/// Lookup returns the preceding mapping, which alone does not establish a span.
impl LineMap {
    fn append(&mut self, entry: LineMapEntry) -> Result<(), MapError> {
        if self.files.get(entry.file as usize).is_none()
            || (entry.expansion_file != u32::MAX && self.expansion_path_of(&entry).is_none())
        {
            return Err(MapError::UnknownFile);
        }
        if entry.expansion_macro != u32::MAX && self.expansion_macro_of(&entry).is_none() {
            return Err(MapError::UnknownMacro);
        }
        if self
            .entries
            .last()
            .is_some_and(|last| entry.output_offset < last.output_offset)
        {
            return Err(MapError::UnorderedOffset);
        }
        self.entries.push(entry);
        Ok(())
    }

    /// Intern a path, returning its entry index.
    pub fn intern_file(&mut self, path: &Path) -> u32 {
        if let Some(pos) = self.files.iter().position(|p| p == path) {
            return pos as u32;
        }
        self.files.push(path.to_path_buf());
        (self.files.len() - 1) as u32
    }

    /// Intern a macro name, returning its entry index.
    pub fn intern_macro(&mut self, name: &str) -> u32 {
        if let Some(&pos) = self.macro_indices.get(name) {
            return pos;
        }
        let pos = self.macros.len() as u32;
        self.macros.push(name.to_string());
        self.macro_indices.insert(name.to_string(), pos);
        pos
    }

    pub fn push(
        &mut self,
        output_offset: u32,
        file: u32,
        line: u32,
        col: u32,
    ) -> Result<(), MapError> {
        self.append(LineMapEntry {
            output_offset,
            file,
            line,
            col,
            expansion_file: u32::MAX,
            expansion_line: 0,
            expansion_col: 0,
            expansion_id: 0,
            expansion_macro: u32::MAX,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_expansion(
        &mut self,
        output_offset: u32,
        file: u32,
        line: u32,
        col: u32,
        expansion_file: u32,
        expansion_line: u32,
        expansion_col: u32,
        expansion_id: u64,
        expansion_macro: u32,
    ) -> Result<(), MapError> {
        self.append(LineMapEntry {
            output_offset,
            file,
            line,
            col,
            expansion_file,
            expansion_line,
            expansion_col,
            expansion_id,
            expansion_macro,
        })
    }

    #[must_use]
    pub fn expansion_path_of(&self, entry: &LineMapEntry) -> Option<&Path> {
        self.files
            .get(entry.expansion_file as usize)
            .map(PathBuf::as_path)
    }

    #[must_use]
    pub fn expansion_macro_of(&self, entry: &LineMapEntry) -> Option<&str> {
        self.macros
            .get(entry.expansion_macro as usize)
            .map(String::as_str)
    }

    #[must_use]
    pub fn lookup(&self, output_offset: usize) -> Option<&LineMapEntry> {
        // Entries are pushed with non-decreasing output offsets.
        let idx = self
            .entries
            .partition_point(|e| e.output_offset as usize <= output_offset);
        if idx == 0 {
            return None;
        }
        self.entries.get(idx - 1)
    }

    /// Original path for an entry.
    #[must_use]
    pub fn path_of(&self, entry: &LineMapEntry) -> Option<&Path> {
        self.files.get(entry.file as usize).map(PathBuf::as_path)
    }
}
