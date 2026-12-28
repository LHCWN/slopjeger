use regex::bytes::RegexSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[derive(Debug, Default)]
pub struct Exclusions {
    patterns: Option<RegexSet>,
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
        })
    }

    pub(super) fn matches(&self, path: &Path) -> bool {
        !path.as_os_str().is_empty()
            && (path.file_name().is_some_and(|name| name == ".git")
                || self.patterns.as_ref().is_some_and(|set| {
                    let parts: Vec<_> = path.iter().map(OsStr::as_encoded_bytes).collect();
                    set.is_match(&parts.join(&b'/'))
                }))
    }

    pub(crate) fn includes(&self, path: &Path) -> bool {
        self.first_excluded(path).is_some()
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
