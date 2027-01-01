use crate::config::digest;
use crate::frontend::{descendants, parse_cpp};
use crate::source::{display_path, ContextPath, Exclusions, Inventory, Snapshot, SourceEntry};
use sha2::{Digest, Sha256};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tree_sitter::{Node, Tree};

pub(super) fn fingerprint(fields: impl IntoIterator<Item = impl AsRef<[u8]>>) -> String {
    let mut hash = Sha256::new();
    for field in fields {
        let field = field.as_ref();
        hash.update((field.len() as u64).to_be_bytes());
        hash.update(field);
    }
    format!("{:x}", hash.finalize())
}

/// Retain a single version of the bytes actually read for each path.
pub(super) struct Recording<'a> {
    snapshot: &'a dyn Snapshot,
    selected: Mutex<BTreeMap<String, PathBuf>>,
    paths: Mutex<BTreeSet<String>>,
    bytes: Mutex<BTreeMap<String, Arc<[u8]>>>,
}

impl<'a> Recording<'a> {
    pub(super) fn new(snapshot: &'a dyn Snapshot) -> Self {
        Self {
            snapshot,
            selected: Mutex::default(),
            paths: Mutex::default(),
            bytes: Mutex::default(),
        }
    }

    pub(super) fn finish(self) -> Sources {
        let selected = self.selected.into_inner().unwrap();
        let mut known = self.paths.into_inner().unwrap();
        known.extend(selected.keys().cloned());
        Sources {
            known,
            selected: selected.keys().cloned().collect(),
            files: self
                .bytes
                .into_inner()
                .unwrap()
                .into_iter()
                .filter(|(_, bytes)| std::str::from_utf8(bytes).is_ok())
                .map(|(path, bytes)| {
                    let selected_path = selected.get(&path).cloned();
                    (
                        path,
                        Source {
                            bytes,
                            parsed: OnceCell::new(),
                            selected_path,
                        },
                    )
                })
                .collect(),
        }
    }
}

impl Snapshot for Recording<'_> {
    fn inventory(&self, exclusions: &Exclusions, extensions: &[String]) -> io::Result<Inventory> {
        let inventory = self.snapshot.inventory(exclusions, extensions)?;
        self.selected.lock().unwrap().extend(
            inventory
                .files
                .iter()
                .map(|entry| (display_path(&entry.path), entry.path.clone())),
        );
        Ok(inventory)
    }

    fn requires_context_probes(&self) -> bool {
        self.snapshot.requires_context_probes()
    }

    fn is_mount_path(&self, path: &Path) -> bool {
        self.snapshot.is_mount_path(path)
    }

    fn context_path(
        &self,
        path: &Path,
        exclusions: &Exclusions,
        extensions: &[String],
    ) -> io::Result<Option<ContextPath>> {
        let result = self.snapshot.context_path(path, exclusions, extensions)?;
        if let Some(ContextPath::File(file)) = &result {
            self.paths.lock().unwrap().insert(display_path(&file.path));
        }
        Ok(result)
    }

    fn read(&self, entry: &SourceEntry) -> io::Result<Vec<u8>> {
        let path = display_path(&entry.path);
        if let Some(source) = self.bytes.lock().unwrap().get(&path).cloned() {
            return Ok(source.to_vec());
        }
        let source = self.snapshot.read(entry)?;
        if source.len() as u64 != entry.size {
            return Ok(source);
        }
        let source = self
            .bytes
            .lock()
            .unwrap()
            .entry(path)
            .or_insert_with(|| Arc::from(source))
            .clone();
        Ok(source.to_vec())
    }
}

pub(super) struct Sources {
    pub(super) known: BTreeSet<String>,
    pub(super) selected: BTreeSet<String>,
    pub(super) files: BTreeMap<String, Source>,
}

pub(super) struct Source {
    bytes: Arc<[u8]>,
    parsed: OnceCell<Option<Parsed>>,
    pub(super) selected_path: Option<PathBuf>,
}

struct Parsed {
    tree: Tree,
    tokens: Vec<Range<usize>>,
    scopes: OnceCell<BTreeMap<String, Vec<Range<usize>>>>,
}

impl Parsed {
    fn new(bytes: &[u8]) -> Option<Self> {
        let tree = parse_cpp(bytes)?;
        let tokens = Self::leaves(tree.root_node(), bytes)
            .into_iter()
            .flat_map(|node| {
                let span = node.byte_range();
                if node.kind() == "preproc_arg" {
                    if let Some(tokens) = Self::replacement_tokens(&bytes[span.clone()]) {
                        return tokens
                            .into_iter()
                            .map(|token| span.start + token.start..span.start + token.end)
                            .collect::<Vec<_>>();
                    }
                }
                vec![span]
            })
            .collect();
        Some(Self {
            tree,
            tokens,
            scopes: OnceCell::new(),
        })
    }

    fn leaves<'a>(root: Node<'a>, bytes: &[u8]) -> Vec<Node<'a>> {
        let mut tokens: Vec<Node<'_>> = Vec::new();
        for node in descendants(root) {
            if node.start_byte() == node.end_byte()
                || tokens
                    .last()
                    .is_some_and(|token| token.end_byte() > node.start_byte())
                || bytes[node.byte_range()].iter().all(u8::is_ascii_whitespace)
                || node.kind() == "comment"
            {
                continue;
            }
            // Keep literal spellings, including whitespace and escapes inside them.
            if node.child_count() == 0
                || matches!(
                    node.kind(),
                    "string_literal" | "raw_string_literal" | "char_literal"
                )
            {
                tokens.push(node);
            }
        }
        tokens
    }

    fn replacement_tokens(bytes: &[u8]) -> Option<Vec<Range<usize>>> {
        let prefix = b"void f() { ";
        let suffix = b"\n; }";
        let fragment = [prefix.as_slice(), bytes, suffix.as_slice()].concat();
        let tree = parse_cpp(&fragment)?;
        let root = tree.root_node();
        if root.has_error() {
            return None;
        }
        Some(
            Self::leaves(root, &fragment)
                .into_iter()
                .map(|node| node.byte_range())
                .filter(|span| span.start >= prefix.len() && span.end <= prefix.len() + bytes.len())
                .map(|span| span.start - prefix.len()..span.end - prefix.len())
                .collect(),
        )
    }
}

impl Source {
    pub(super) fn text(&self) -> &str {
        std::str::from_utf8(&self.bytes).expect("recorded UTF-8 source")
    }

    pub(super) fn root(&self) -> Option<Node<'_>> {
        Some(self.parsed()?.tree.root_node())
    }

    pub(super) fn next_line(&self, byte: usize) -> Range<usize> {
        let after = &self.bytes[byte..];
        let Some(newline) = after.iter().position(|&byte| byte == b'\n') else {
            return self.bytes.len()..self.bytes.len();
        };
        let start = byte + newline + 1;
        let end = self.bytes[start..]
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(self.bytes.len(), |offset| start + offset);
        start..end
    }

    pub(super) fn target_tokens(&self, line: Range<usize>) -> Vec<&[u8]> {
        let Some(first) = self.token_range(&line).first().cloned() else {
            return Vec::new();
        };
        // A wrapped statement keeps the same first token and syntax extent.
        let target = std::iter::successors(self.node(first.clone()), Node::parent)
            .take_while(|node| node.start_byte() == first.start && !node.has_error())
            .last()
            .map_or(first, |node| {
                scope_prefix(node).unwrap_or_else(|| node.byte_range())
            });
        self.tokens(target)
    }

    pub(super) fn token_index(&self, byte: usize) -> Option<usize> {
        Some(
            self.parsed()?
                .tokens
                .partition_point(|token| token.end <= byte),
        )
    }

    pub(super) fn same_tokens(&self, other: &Self) -> bool {
        self.parsed().is_some()
            && other.parsed().is_some()
            && self.tokens(0..self.bytes.len()) == other.tokens(0..other.bytes.len())
    }
    fn parsed(&self) -> Option<&Parsed> {
        self.parsed
            .get_or_init(|| Parsed::new(&self.bytes))
            .as_ref()
    }

    fn token_range(&self, range: &Range<usize>) -> &[Range<usize>] {
        if range.is_empty() {
            return &[];
        }
        let Some(parsed) = self.parsed() else {
            return &[];
        };
        let start = parsed
            .tokens
            .partition_point(|token| token.end <= range.start);
        let end = parsed
            .tokens
            .partition_point(|token| token.start < range.end);
        &parsed.tokens[start..end.max(start)]
    }

    pub(super) fn tokens(&self, range: Range<usize>) -> Vec<&[u8]> {
        self.token_range(&range)
            .iter()
            .map(|token| &self.bytes[token.start.max(range.start)..token.end.min(range.end)])
            .collect()
    }

    fn normalized(&self, range: Range<usize>) -> String {
        fingerprint(self.tokens(range))
    }

    fn node(&self, range: Range<usize>) -> Option<Node<'_>> {
        self.parsed()?
            .tree
            .root_node()
            .descendant_for_byte_range(range.start, range.end)
    }

    fn scope_parts(&self, node: Node<'_>) -> Vec<String> {
        let mut parts = Vec::new();
        let mut node = Some(node);
        while let Some(current) = node {
            if let Some(prefix) = scope_prefix(current) {
                parts.push(self.normalized(prefix));
            }
            node = current.parent();
        }
        parts
    }

    pub(super) fn anchor(&self, range: Range<usize>) -> String {
        fingerprint(
            self.node(range)
                .map_or_else(Vec::new, |node| self.scope_parts(node)),
        )
    }

    pub(super) fn contains(&self, tokens: &[&[u8]], anchor: &str) -> bool {
        // A location can be a subrange of an opaque token (e.g. macro replacement).
        // A partial match is enough to withhold a claim that the evidence changed.
        self.parsed().is_none()
            || tokens.is_empty()
            || tokens.iter().any(|token| token.is_empty())
            || self.matching_ranges(tokens, anchor, true).next().is_some()
    }

    pub(super) fn unique_match(&self, tokens: &[&[u8]], anchor: &str) -> Option<Range<usize>> {
        let mut matches = self.matching_ranges(tokens, anchor, false);
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    fn matching_ranges<'a>(
        &'a self,
        tokens: &'a [&'a [u8]],
        anchor: &'a str,
        allow_partial: bool,
    ) -> impl Iterator<Item = Range<usize>> + 'a {
        let scopes = self
            .parsed()
            .filter(|_| !tokens.is_empty() && tokens.iter().all(|token| !token.is_empty()))
            .and_then(|parsed| {
                parsed
                    .scopes
                    .get_or_init(|| {
                        let root = parsed.tree.root_node();
                        let mut scopes = BTreeMap::<_, Vec<_>>::new();
                        scopes.insert(
                            fingerprint(std::iter::empty::<&str>()),
                            vec![root.byte_range()],
                        );
                        for node in descendants(root).filter(|&node| scope_prefix(node).is_some()) {
                            scopes
                                .entry(fingerprint(self.scope_parts(node)))
                                .or_default()
                                .push(node.byte_range());
                        }
                        scopes
                    })
                    .get(anchor)
            });
        scopes
            .into_iter()
            .flatten()
            .flat_map(|scope| self.token_range(scope).windows(tokens.len()))
            .filter_map(move |candidate| {
                let matches =
                    candidate
                        .iter()
                        .zip(tokens)
                        .enumerate()
                        .all(|(index, (range, token))| {
                            let bytes = &self.bytes[range.clone()];
                            if !allow_partial {
                                bytes == *token
                            } else if index == 0 && tokens.len() == 1 {
                                bytes.windows(token.len()).any(|window| window == *token)
                            } else if index == 0 {
                                bytes.ends_with(token)
                            } else if index + 1 == tokens.len() {
                                bytes.starts_with(token)
                            } else {
                                bytes == *token
                            }
                        });
                let range = candidate[0].start..candidate.last().unwrap().end;
                (matches && self.anchor(range.clone()) == anchor).then_some(range)
            })
    }

    fn declarations(&self, with_body: bool) -> BTreeSet<String> {
        let Some(parsed) = self.parsed() else {
            return BTreeSet::new();
        };
        descendants(parsed.tree.root_node())
            .filter(|node| node.kind() == "function_definition" && !node.has_error())
            .map(|node| {
                let site = node.byte_range();
                let anchor = self.anchor(site.clone());
                if with_body {
                    fingerprint([anchor, self.normalized(site)])
                } else {
                    anchor
                }
            })
            .collect()
    }
}

fn scope_prefix(node: Node<'_>) -> Option<Range<usize>> {
    match node.kind() {
        "function_definition" => node
            .child_by_field_name("body")
            .map(|body| node.start_byte()..body.start_byte()),
        "namespace_definition" | "class_specifier" | "struct_specifier" | "union_specifier" => node
            .child_by_field_name("name")
            .map(|name| name.byte_range()),
        "template_declaration" => node
            .child_by_field_name("parameters")
            .map(|parameters| parameters.byte_range()),
        "preproc_if" | "preproc_ifdef" | "preproc_elif" | "preproc_elifdef" | "preproc_else" => {
            node.child_by_field_name("condition")
                .or_else(|| node.child_by_field_name("name"))
                .or_else(|| node.child(0))
                .map(|header| node.start_byte()..header.end_byte())
        }
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct Moves<'a> {
    pub(super) old_for_new: BTreeMap<&'a str, &'a str>,
    pub(super) new_for_old: BTreeMap<&'a str, &'a str>,
    pub(super) ambiguous_old: BTreeSet<&'a str>,
    pub(super) ambiguous_new: BTreeSet<&'a str>,
}

impl<'a> Moves<'a> {
    pub(super) fn between(
        old: &'a Sources,
        new: &'a Sources,
        absent_in_old: impl Fn(&str) -> bool,
        absent_in_new: impl Fn(&str) -> bool,
    ) -> Self {
        let mut result = Self::default();
        for path in old.known.intersection(&new.known) {
            result.old_for_new.insert(path, path);
            result.new_for_old.insert(path, path);
        }
        // A context probe records what was used, without enumerating alternate
        // headers outside the selection. Infer moves only from inventories.
        let removed = old
            .selected
            .difference(&new.known)
            .filter(|path| absent_in_new(path))
            .filter_map(|path| Some((path.as_str(), old.files.get(path)?)))
            .collect::<Vec<_>>();
        let added = new
            .selected
            .difference(&old.known)
            .filter(|path| absent_in_old(path))
            .filter_map(|path| Some((path.as_str(), new.files.get(path)?)))
            .collect::<Vec<_>>();
        result.pair(
            &removed,
            &added,
            |source| BTreeSet::from([digest(&source.bytes)]),
            true,
        );
        result.pair(&removed, &added, |source| source.declarations(true), true);
        result.pair(&removed, &added, |source| source.declarations(false), false);
        result
    }

    fn pair(
        &mut self,
        old: &[(&'a str, &'a Source)],
        new: &[(&'a str, &'a Source)],
        keys: impl Fn(&Source) -> BTreeSet<String>,
        validate: bool,
    ) {
        type Buckets<'a> = BTreeMap<String, Vec<&'a str>>;
        let index = |sources: &[(&'a str, &'a Source)],
                     paired: &BTreeMap<&str, &str>,
                     ambiguous: &BTreeSet<&str>| {
            let mut index: Buckets<'a> = BTreeMap::new();
            for &(path, source) in sources {
                if !paired.contains_key(path) && !ambiguous.contains(path) {
                    for key in keys(source) {
                        index.entry(key).or_default().push(path);
                    }
                }
            }
            index
        };
        let old_keys = index(old, &self.new_for_old, &self.ambiguous_old);
        let new_keys = index(new, &self.old_for_new, &self.ambiguous_new);
        let mut candidates = BTreeSet::new();
        for (key, old_paths) in &old_keys {
            let Some(new_paths) = new_keys.get(key) else {
                continue;
            };
            match (old_paths.as_slice(), new_paths.as_slice()) {
                ([old_path], [new_path]) if validate => {
                    candidates.insert((*old_path, *new_path));
                }
                _ => {
                    self.ambiguous_old.extend(old_paths);
                    self.ambiguous_new.extend(new_paths);
                }
            }
        }
        let mut old_counts = BTreeMap::new();
        let mut new_counts = BTreeMap::new();
        for &(old_path, new_path) in &candidates {
            *old_counts.entry(old_path).or_insert(0) += 1;
            *new_counts.entry(new_path).or_insert(0) += 1;
        }
        // Propagate competing evidence across the entire candidate component.
        let mut pending = Vec::new();
        let mut from_old = BTreeMap::<_, Vec<_>>::new();
        let mut from_new = BTreeMap::<_, Vec<_>>::new();
        for &(old_path, new_path) in &candidates {
            from_old.entry(old_path).or_default().push(new_path);
            from_new.entry(new_path).or_default().push(old_path);
            if old_counts[old_path] > 1 || self.ambiguous_old.contains(old_path) {
                pending.push((true, old_path));
            }
            if new_counts[new_path] > 1 || self.ambiguous_new.contains(new_path) {
                pending.push((false, new_path));
            }
        }
        while let Some((is_old, path)) = pending.pop() {
            let opposite = if is_old {
                self.ambiguous_old.insert(path);
                (&mut self.ambiguous_new, from_old.remove(path))
            } else {
                self.ambiguous_new.insert(path);
                (&mut self.ambiguous_old, from_new.remove(path))
            };
            for other in opposite.1.into_iter().flatten() {
                if opposite.0.insert(other) {
                    pending.push((!is_old, other));
                }
            }
        }
        for (old_path, new_path) in candidates {
            if !self.ambiguous_old.contains(old_path) && !self.ambiguous_new.contains(new_path) {
                self.old_for_new.insert(new_path, old_path);
                self.new_for_old.insert(old_path, new_path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_range_inside_a_token_does_not_supply_evidence() {
        let source = Source {
            bytes: Arc::from(&b"int value;"[..]),
            parsed: OnceCell::new(),
            selected_path: None,
        };
        let anchor = source.anchor(5..5);
        assert!(source.tokens(5..5).is_empty());
        assert!(source.contains(&[b""], &anchor));
        assert_eq!(source.unique_match(&[b""], &anchor), None);
        assert_eq!(source.unique_match(&[b"value"], &anchor), Some(4..9));
    }
}
