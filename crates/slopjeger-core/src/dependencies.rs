// Adapted from Pathologist, copyright (c) 2024 trace contributors.
// See LICENSE-Pathologist and THIRD_PARTY.md.
//! Literal C++ include dependencies for one in-memory snapshot and search order.
//! Resolution describes a path match, not proof of preprocessor execution.
use crate::frontend::parse_cpp;
use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::ops::Bound::{Included, Unbounded};
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    Resolved(PathBuf),
    Missing,
    Conditional,
    Unsupported,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Include {
    pub spelling: Range<usize>,
    pub target: Target,
}

#[derive(Debug, Default)]
pub struct IncludeGraph {
    edges: BTreeMap<PathBuf, Vec<Include>>,
    reverse: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    incomplete: BTreeSet<PathBuf>,
}

type Snapshot<'a> = BTreeMap<PathBuf, &'a [u8]>;

fn normalize(
    path: &Path,
    mut visit_parent: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<Option<PathBuf>> {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => result.push(name),
            Component::CurDir => (),
            Component::ParentDir if !result.as_os_str().is_empty() => {
                visit_parent(&result)?;
                result.pop();
            }
            _ => return Ok(None),
        }
    }
    Ok(Some(result))
}

pub(crate) fn resolve_include<K: Borrow<Path> + Ord, V>(
    from: &Path,
    literal: &str,
    roots: &[PathBuf],
    files: &BTreeMap<K, V>,
) -> Target {
    resolve_include_with(
        from,
        literal,
        roots,
        |path| Ok(files.contains_key(path)),
        |prefix| {
            Ok(files
                .range::<Path, _>((Included(prefix), Unbounded))
                .next()
                .is_some_and(|(path, _)| {
                    path.borrow() != prefix && path.borrow().starts_with(prefix)
                }))
        },
    )
    .expect("inventory lookup is infallible")
}

pub(crate) fn resolve_include_with(
    from: &Path,
    literal: &str,
    roots: &[PathBuf],
    mut contains_file: impl FnMut(&Path) -> io::Result<bool>,
    mut contains_directory: impl FnMut(&Path) -> io::Result<bool>,
) -> io::Result<Target> {
    let (local_first, name) = match literal.as_bytes() {
        [b'"', .., b'"'] => (from.parent(), &literal[1..literal.len() - 1]),
        [b'<', .., b'>'] => (None, &literal[1..literal.len() - 1]),
        _ => return Ok(Target::Unsupported),
    };
    // Path components discard trailing separators and dots, but these
    // spellings require a directory even when the normalized path is a file.
    if matches!(name.rsplit('/').next(), Some("" | "." | ".."))
        || name.contains(['\\', ':', '\0'])
        || Path::new(name).is_absolute()
    {
        return Ok(Target::Unsupported);
    }
    for dir in local_first
        .into_iter()
        .chain(roots.iter().map(PathBuf::as_path))
    {
        let mut verified = true;
        let Some(candidate) = normalize(&dir.join(name), |prefix| {
            verified &= contains_directory(prefix)?;
            Ok(())
        })?
        else {
            return Ok(Target::Unsupported);
        };
        if contains_file(&candidate)? {
            // An unlisted directory may be empty or excluded. Its presence
            // could determine whether this root shadows any later root.
            return Ok(if verified {
                Target::Resolved(candidate)
            } else {
                Target::Unsupported
            });
        }
    }
    Ok(Target::Missing)
}

// Tree-sitter splits a spliced keyword between the directive and argument.
// Inspect the whole preproc_call, without interpreting comments or strings as directives.
fn unsupported_include(bytes: &[u8]) -> bool {
    let logical = String::from_utf8_lossy(bytes)
        .replace("\\\r\n", "")
        .replace("\\\n", "");
    let keyword = logical
        .trim_start_matches('#')
        .trim_start()
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next();
    matches!(keyword, Some("include" | "include_next" | "import"))
}

impl IncludeGraph {
    /// Inputs use normalized project-relative paths. No host files are probed.
    pub fn build(files: &Snapshot<'_>, roots: &[PathBuf]) -> Self {
        let mut graph = Self::default();
        for (path, source) in files {
            let includes = graph.edges.entry(path.clone()).or_default();
            // Terminate the last preprocessing line without shifting any source
            // bytes. Keep normal error handling for malformed include arguments.
            let terminated;
            let input = if source.is_empty() || source.ends_with(b"\n") {
                *source
            } else {
                terminated = [*source, b"\n"].concat();
                &terminated
            };
            let Some(tree) = parse_cpp(input) else {
                graph.incomplete.insert(path.clone());
                continue;
            };
            let root = tree.root_node();
            if root.has_error() {
                graph.incomplete.insert(path.clone());
            }
            let mut cursor = root.walk();
            'walk: loop {
                let node = cursor.node();
                if node.kind() == "preproc_call" && unsupported_include(&input[node.byte_range()]) {
                    graph.incomplete.insert(path.clone());
                }
                if node.kind() == "preproc_include" {
                    let arg = node.child_by_field_name("path");
                    let target = match arg {
                        _ if node.has_error() => Target::Unsupported,
                        _ if node.parent().is_some_and(|parent| {
                            matches!(
                                parent.kind(),
                                "preproc_if"
                                    | "preproc_ifdef"
                                    | "preproc_else"
                                    | "preproc_elif"
                                    | "preproc_elifdef"
                            )
                        }) =>
                        {
                            Target::Conditional
                        }
                        _ if node.parent() != Some(root) => Target::Unsupported,
                        Some(n) if matches!(n.kind(), "string_literal" | "system_lib_string") => {
                            n.utf8_text(input).map_or(Target::Unsupported, |text| {
                                resolve_include(path, text, roots, files)
                            })
                        }
                        _ => Target::Unsupported,
                    };
                    if let Target::Resolved(to) = &target {
                        graph
                            .reverse
                            .entry(to.clone())
                            .or_default()
                            .insert(path.clone());
                    } else {
                        graph.incomplete.insert(path.clone());
                    }
                    let mut spelling = arg.unwrap_or(node).byte_range();
                    spelling.end = spelling.end.min(source.len());
                    includes.push(Include { spelling, target });
                }
                if cursor.goto_first_child() {
                    continue;
                }
                while !cursor.goto_next_sibling() {
                    if !cursor.goto_parent() {
                        break 'walk;
                    }
                }
            }
        }
        graph
    }

    pub fn includes(&self, path: &Path) -> Option<&[Include]> {
        self.edges.get(path).map(Vec::as_slice)
    }

    pub fn incomplete_files(&self) -> &BTreeSet<PathBuf> {
        &self.incomplete
    }

    /// Transitive dependencies, including the starting file if present.
    pub fn reachable_paths<'a>(&'a self, start: &'a Path) -> BTreeSet<&'a Path> {
        self.walk(start, false)
    }

    /// Transitive includers, including the header itself if present.
    pub fn affected_paths<'a>(&'a self, start: &'a Path) -> BTreeSet<&'a Path> {
        self.walk(start, true)
    }

    fn walk<'a>(&'a self, start: &'a Path, reverse: bool) -> BTreeSet<&'a Path> {
        let mut seen = BTreeSet::new();
        let mut queue = VecDeque::new();
        if self.edges.contains_key(start) {
            seen.insert(start);
            queue.push_back(start);
        }
        while let Some(node) = queue.pop_front() {
            let mut visit = |neighbor: &'a Path| {
                if seen.insert(neighbor) {
                    queue.push_back(neighbor);
                }
            };
            if reverse {
                for from in self.reverse.get(node).into_iter().flatten() {
                    visit(from);
                }
            } else {
                for include in &self.edges[node] {
                    if let Target::Resolved(to) = &include.target {
                        visit(to);
                    }
                }
            }
        }
        seen
    }
}
