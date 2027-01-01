use super::path_bytes;
use regex::bytes::RegexSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Default)]
pub struct Exclusions {
    patterns: Option<RegexSet>,
    descendant_prefixes: Option<RegexSet>,
}

impl Exclusions {
    pub fn new(patterns: &[String]) -> Result<Self, String> {
        let expressions = patterns
            .iter()
            .map(|pattern| expression(pattern))
            .collect::<Result<Vec<_>, _>>()?;
        let patterns = RegexSet::new(expressions).map_err(|error| error.to_string())?;
        Ok(Self {
            patterns: Some(patterns),
            descendant_prefixes: None,
        })
    }

    pub(crate) fn with_descendant_prefixes(patterns: &[String]) -> Result<Self, String> {
        let mut matcher = Self::new(patterns)?;
        // A missing directory can intersect a glob if its path matches a
        // component prefix from which the glob can still be completed.
        let prefixes = patterns
            .iter()
            .map(|pattern| pattern.trim_end_matches('/'))
            .flat_map(|pattern| {
                pattern
                    .match_indices('/')
                    .map(move |(index, _)| &pattern[..index])
            })
            .map(expression)
            .collect::<Result<Vec<_>, _>>()?;
        matcher.descendant_prefixes =
            Some(RegexSet::new(prefixes).map_err(|error| error.to_string())?);
        Ok(matcher)
    }

    pub(crate) fn could_include_subtree(&self, path: &[u8]) -> bool {
        (path.is_empty() && self.patterns.as_ref().is_some_and(|set| !set.is_empty()))
            || self.includes_raw(path)
            || self
                .descendant_prefixes
                .as_ref()
                .is_some_and(|set| set.is_match(path))
    }

    pub(super) fn matches(&self, path: &Path) -> bool {
        !path.as_os_str().is_empty()
            && (path.file_name().is_some_and(|name| name == ".git")
                || self
                    .patterns
                    .as_ref()
                    .is_some_and(|set| set.is_match(&path_bytes(path))))
    }

    pub(crate) fn includes(&self, path: &Path) -> bool {
        self.first_excluded(path).is_some()
    }

    /// Match a Git path before interpreting its bytes as native path components.
    pub(crate) fn includes_raw(&self, path: &[u8]) -> bool {
        std::iter::once(path)
            .chain(
                path.iter()
                    .enumerate()
                    .filter_map(|(index, &byte)| (byte == b'/').then_some(&path[..index])),
            )
            .any(|prefix| {
                prefix.rsplit(|&byte| byte == b'/').next() == Some(b".git")
                    || self
                        .patterns
                        .as_ref()
                        .is_some_and(|set| set.is_match(prefix))
            })
    }

    pub(super) fn first_excluded(&self, path: &Path) -> Option<PathBuf> {
        path.ancestors()
            .filter(|path| self.matches(path))
            .last()
            .map(Path::to_owned)
    }
}

// Root-relative globs with whole-component **, and component-local * and ?.
fn expression(pattern: &str) -> Result<String, String> {
    let pattern = pattern.trim_end_matches('/');
    let mut parts = pattern.split('/').peekable();
    let mut result = String::from(r"\A");
    while let Some(part) = parts.next() {
        if part.is_empty()
            || matches!(part, "." | "..")
            || part.contains(['[', ']', '{', '}', '\\'])
        {
            return Err(format!("invalid exclusion glob: {pattern:?}"));
        }
        if part == "**" {
            if parts.peek().is_some() {
                result.push_str("(?-u:[^/]+/)*");
            } else {
                result.push_str("(?s-u:.*)");
            }
            continue;
        }
        if part.contains("**") {
            return Err(format!(
                "** must be a whole component in exclusion glob: {pattern:?}"
            ));
        }
        for character in part.chars() {
            match character {
                // Wildcards spanning arbitrary text also accept non-Unicode path units.
                '*' => result.push_str("(?-u:[^/]*)"),
                '?' => result.push_str("[^/]"),
                literal => result.push_str(&regex::escape(&literal.to_string())),
            }
        }
        if parts.peek() == Some(&"**") && parts.clone().nth(1).is_none() {
            result.push_str("(?:/(?s-u:.*))?");
            break;
        }
        if parts.peek().is_some() {
            result.push('/');
        }
    }
    result.push_str(r"\z");
    Ok(result)
}
