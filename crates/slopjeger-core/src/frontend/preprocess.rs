//! Bounded preprocessing for semantic consumers. Each run starts with fresh
//! macro state and opens files only through the supplied snapshot inventory.
mod lexer;
mod origin;

pub use origin::{Expansion, Origin, SourceSpan};

use super::parse_cpp;
use crate::dependencies::{resolve_include, resolve_include_with, Target};
use crate::source::{
    relative_path, source_extension, ContextPath, Exclusions, Inventory, Snapshot, SourceEntry,
};
use lexer::{splice_end, Kind, Lexer, Line, Token};
use origin::Origins;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tree_sitter::Tree;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    include_roots: Vec<PathBuf>,
    defines: BTreeMap<String, u64>,
}

impl Context {
    /// Defines use NAME or NAME=decimal, with a bare NAME meaning 1.
    pub fn new(roots: &[PathBuf], defines: &[String]) -> io::Result<Self> {
        let include_roots = roots
            .iter()
            .map(|root| relative_path(root))
            .collect::<io::Result<_>>()?;
        let mut values = BTreeMap::new();
        for define in defines {
            let (name, value) = define.split_once('=').unwrap_or((define, "1"));
            let value = decimal(value).filter(|_| macro_name(name)).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("invalid define: {define}"),
                )
            })?;
            if values.insert(name.to_owned(), value).is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("duplicate define: {name}"),
                ));
            }
        }
        Ok(Self {
            include_roots,
            defines: values,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub file_bytes: u64,
    /// Counts input on every visit, including reprocessing an unguarded header.
    pub input_bytes: u64,
    pub output_bytes: usize,
    pub include_depth: usize,
    pub file_visits: usize,
    pub expansions: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            file_bytes: 4_000_000,
            input_bytes: 16_000_000,
            output_bytes: 16_000_000,
            include_depth: 32,
            file_visits: 256,
            expansions: 65_536,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub file_visits: usize,
    pub input_bytes: u64,
    pub output_bytes: usize,
    pub expansions: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncludeSite {
    pub literal: SourceSpan,
    pub target: PathBuf,
}

// Arm outcomes adapted from Pathologist (c) 2024 trace contributors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmOutcome {
    Taken,
    Skipped,
    Unevaluated,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MacroOrigin {
    Configured,
    Source(SourceSpan),
    Undefined,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConditionalArm {
    pub directive: SourceSpan,
    pub outcome: ArmOutcome,
    pub consulted: Option<(String, MacroOrigin)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverageReason {
    MissingEntry,
    MissingInclude,
    UnsupportedInclude,
    ReadFailed,
    InvalidUtf8,
    UnsupportedSource,
    UnsupportedDirective,
    InvalidConditional,
    UnsupportedCondition,
    UnsupportedMacro,
    FileByteLimit,
    InputByteLimit,
    OutputByteLimit,
    IncludeDepthLimit,
    FileVisitLimit,
    ExpansionLimit,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CoverageGap {
    pub at: SourceSpan,
    pub reason: CoverageReason,
}

#[derive(Debug)]
pub struct TranslationUnit {
    pub entry: PathBuf,
    pub context: Context,
    pub includes: Vec<IncludeSite>,
    pub arms: Vec<ConditionalArm>,
    pub stats: Stats,
    gap: Option<CoverageGap>,
    output: String,
    origins: Origins,
    sources: BTreeMap<Arc<Path>, Arc<str>>,
    entry_conditionals: Vec<Range<usize>>,
}

impl TranslationUnit {
    /// True when the supported preprocessing pass reached the end of the unit.
    pub fn is_complete(&self) -> bool {
        self.gap.is_none()
    }

    pub fn coverage_gap(&self) -> Option<&CoverageGap> {
        self.gap.as_ref()
    }

    /// The output prefix is available for inspection even if preprocessing stopped.
    pub fn text(&self) -> &str {
        &self.output
    }

    /// Incomplete preprocessing cannot supply a tree for definite semantic analysis.
    pub fn parse(&self) -> Option<Tree> {
        self.is_complete()
            .then(|| parse_cpp(self.output.as_bytes()))
            .flatten()
    }

    /// Resolve a nonempty range only when its spelling or invocation is proven.
    pub fn origin(&self, bytes: Range<usize>) -> Option<Origin> {
        if !self.output.is_char_boundary(bytes.start) || !self.output.is_char_boundary(bytes.end) {
            return None;
        }
        self.origins.lookup(bytes)
    }

    pub(crate) fn source(&self, path: &Path) -> Option<&str> {
        self.sources.get(path).map(AsRef::as_ref)
    }

    pub(crate) fn is_unconditional_entry_spelling(&self, bytes: Range<usize>) -> bool {
        let Some(span) = self.origin(bytes).and_then(|origin| origin.spelling) else {
            return false;
        };
        span.path.as_ref() == self.entry
            && self
                .entry_conditionals
                .get(
                    self.entry_conditionals
                        .partition_point(|block| block.end <= span.bytes.start),
                )
                .is_none_or(|block| span.bytes.end <= block.start)
    }
}

pub struct Preprocessor<'a> {
    snapshot: &'a dyn Snapshot,
    files: BTreeMap<&'a Path, &'a SourceEntry>,
    context_paths: Option<(&'a Exclusions, &'a [String])>,
}

impl<'a> Preprocessor<'a> {
    /// Use the inventory after applying the caller's source selection and exclusions.
    pub fn new(snapshot: &'a dyn Snapshot, inventory: &'a Inventory) -> Self {
        Self {
            snapshot,
            files: inventory
                .files
                .iter()
                .map(|entry| (entry.path.as_path(), entry))
                .collect(),
            context_paths: None,
        }
    }

    pub(crate) fn with_context_paths(
        mut self,
        exclusions: &'a Exclusions,
        extensions: &'a [String],
    ) -> Self {
        self.context_paths = Some((exclusions, extensions));
        self
    }

    fn include_entry(
        &self,
        from: &Path,
        literal: &str,
        roots: &[PathBuf],
    ) -> Result<SourceEntry, CoverageReason> {
        let mut found = None;
        let target = if let Some((exclusions, extensions)) = self.context_paths {
            let probe = |path: &Path| self.snapshot.context_path(path, exclusions, extensions);
            resolve_include_with(
                from,
                literal,
                roots,
                |path| {
                    found = match self.files.get(path) {
                        Some(&entry) => Some(entry.clone()),
                        None if source_extension(path, extensions) => match probe(path)? {
                            Some(ContextPath::File(entry)) => Some(*entry),
                            _ => None,
                        },
                        None => None,
                    };
                    Ok(found.is_some())
                },
                |path| Ok(matches!(probe(path)?, Some(ContextPath::Directory))),
            )
            .map_err(|error| {
                if error.kind() == io::ErrorKind::Unsupported {
                    CoverageReason::UnsupportedInclude
                } else {
                    CoverageReason::ReadFailed
                }
            })?
        } else {
            resolve_include(from, literal, roots, &self.files)
        };
        match target {
            Target::Resolved(path) => found
                .or_else(|| self.files.get(path.as_path()).map(|&entry| entry.clone()))
                .ok_or(CoverageReason::MissingEntry),
            Target::Missing => Err(CoverageReason::MissingInclude),
            _ => Err(CoverageReason::UnsupportedInclude),
        }
    }

    pub fn run(&self, entry: &Path, context: &Context, limits: Limits) -> TranslationUnit {
        self.run_with_entry(entry, context, limits, None)
    }

    pub(crate) fn run_with_entry(
        &self,
        entry: &Path,
        context: &Context,
        limits: Limits,
        text: Option<&str>,
    ) -> TranslationUnit {
        let entry = relative_path(entry).unwrap_or_else(|_| entry.to_owned());
        let sources = text
            .into_iter()
            .map(|text| (Arc::from(entry.as_path()), Arc::from(text)))
            .collect();
        let mut run = Run {
            provider: self,
            limits,
            macros: context
                .defines
                .iter()
                .map(|(name, &value)| {
                    (
                        name.clone(),
                        Macro {
                            body: Body::Number(value),
                            replacement: None,
                        },
                    )
                })
                .collect(),
            undefined_target_macros: BTreeSet::new(),
            once: BTreeSet::new(),
            unit: TranslationUnit {
                entry: entry.clone(),
                context: context.clone(),
                includes: Vec::new(),
                arms: Vec::new(),
                stats: Stats::default(),
                gap: None,
                output: String::new(),
                origins: Origins::default(),
                sources,
                entry_conditionals: Vec::new(),
            },
        };
        let at = SourceSpan {
            path: Arc::from(entry.as_path()),
            bytes: 0..0,
        };
        run.unit.gap = self
            .files
            .get(entry.as_path())
            .ok_or_else(|| gap(CoverageReason::MissingEntry, &at))
            .and_then(|entry| run.file(entry, &at, 0))
            .err();
        run.unit.stats.output_bytes = run.unit.output.len();
        run.unit
    }
}

struct Run<'a, 'b> {
    provider: &'a Preprocessor<'b>,
    limits: Limits,
    macros: BTreeMap<String, Macro>,
    undefined_target_macros: BTreeSet<String>,
    once: BTreeSet<PathBuf>,
    unit: TranslationUnit,
}

struct File {
    path: Arc<Path>,
    text: Arc<str>,
}

impl File {
    fn span(&self, bytes: Range<usize>) -> SourceSpan {
        SourceSpan {
            path: Arc::clone(&self.path),
            bytes,
        }
    }
}

#[derive(Clone)]
struct Macro {
    body: Body,
    replacement: Option<Replacement>,
}

#[derive(Clone)]
enum Body {
    Number(u64),
    Forward {
        prefix: Range<usize>,
        suffix: Range<usize>,
        names: Vec<String>,
    },
    Unsupported {
        function_like: bool,
    },
}

impl Body {
    fn is_function_like(&self) -> bool {
        matches!(
            self,
            Self::Forward { .. }
                | Self::Unsupported {
                    function_like: true
                }
        )
    }
}

#[derive(Clone)]
struct Replacement {
    file: Arc<str>,
    span: SourceSpan,
}

struct Branch {
    opening: SourceSpan,
    parent_active: bool,
    taken: bool,
    active: bool,
    saw_else: bool,
}

type Step<T = ()> = Result<T, CoverageGap>;
type Condition = (bool, Option<(String, MacroOrigin)>);

fn gap(reason: CoverageReason, at: &SourceSpan) -> CoverageGap {
    CoverageGap {
        reason,
        at: at.clone(),
    }
}

fn macro_name(name: &str) -> bool {
    !implementation_macro(name)
        && !matches!(
            name,
            "defined"
                | "and"
                | "and_eq"
                | "bitand"
                | "bitor"
                | "compl"
                | "not"
                | "not_eq"
                | "or"
                | "or_eq"
                | "xor"
                | "xor_eq"
        )
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn implementation_macro(name: &str) -> bool {
    name.starts_with("__") || name == "_Pragma"
}

fn target_macro(name: &str) -> bool {
    matches!(
        name,
        "_WIN32"
            | "_WIN64"
            | "_OPENMP"
            | "_MT"
            | "_DLL"
            | "_DEBUG"
            | "_CPPRTTI"
            | "_CPPUNWIND"
            | "_MANAGED"
    ) || name.starts_with("_M_")
        || name.starts_with("_MSC_")
        || name.starts_with("_MSVC_")
}

fn decimal(text: &str) -> Option<u64> {
    if text.starts_with('0') && text.len() > 1 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<i64>().ok().map(|n| n as u64)
}

fn spell<'a>(tokens: &[Token], text: &'a str) -> Vec<&'a str> {
    tokens
        .iter()
        .map(|token| &text[token.span.clone()])
        .collect()
}

impl Run<'_, '_> {
    fn unknown_target_macro(&self, name: &str) -> bool {
        target_macro(name)
            && !self.macros.contains_key(name)
            && !self.undefined_target_macros.contains(name)
    }

    fn file(&mut self, entry: &SourceEntry, at: &SourceSpan, depth: usize) -> Step {
        let path = entry.path.as_path();
        if self.once.contains(path) {
            return Ok(());
        }
        if depth > self.limits.include_depth.min(64) {
            return Err(gap(CoverageReason::IncludeDepthLimit, at));
        }
        if self.unit.stats.file_visits >= self.limits.file_visits {
            return Err(gap(CoverageReason::FileVisitLimit, at));
        }
        if entry.size > self.limits.file_bytes {
            return Err(gap(CoverageReason::FileByteLimit, at));
        }
        if entry.size > self.limits.input_bytes - self.unit.stats.input_bytes {
            return Err(gap(CoverageReason::InputByteLimit, at));
        }
        self.unit.stats.file_visits += 1;
        self.unit.stats.input_bytes += entry.size;
        let text = if let Some(text) = self.unit.sources.get(path) {
            if text.len() as u64 != entry.size {
                return Err(gap(CoverageReason::ReadFailed, at));
            }
            Arc::clone(text)
        } else {
            let bytes = self
                .provider
                .snapshot
                .read(entry)
                .ok()
                .filter(|bytes| bytes.len() as u64 == entry.size)
                .ok_or_else(|| gap(CoverageReason::ReadFailed, at))?;
            let text: Arc<str> = Arc::from(
                String::from_utf8(bytes).map_err(|_| gap(CoverageReason::InvalidUtf8, at))?,
            );
            self.unit.sources.insert(Arc::from(path), Arc::clone(&text));
            text
        };
        let file = File {
            path: Arc::from(path),
            text,
        };
        let bytes = file.text.as_bytes();
        if let Some(offset) = file
            .text
            .match_indices('\r')
            .map(|(index, _)| index)
            .find(|&index| bytes.get(index + 1) != Some(&b'\n'))
        {
            return Err(gap(
                CoverageReason::UnsupportedSource,
                &file.span(offset..offset + 1),
            ));
        }
        let mut branches: Vec<Branch> = Vec::new();
        let mut lexer = Lexer::new(&file.text);
        let mut scratch = Vec::new();
        while let Some(line) = lexer.next_line(scratch) {
            let entry_opening =
                (depth == 0 && branches.len() == 1).then(|| branches[0].opening.bytes.start);
            self.line(&file, &line, &mut branches, depth)?;
            if let Some(start) = entry_opening.filter(|_| branches.is_empty()) {
                self.unit.entry_conditionals.push(start..line.span.end);
            }
            scratch = line.tokens;
        }
        if let Some(branch) = branches.first() {
            return Err(gap(CoverageReason::InvalidConditional, &branch.opening));
        }
        if !self.unit.output.is_empty() && !self.unit.output.ends_with('\n') {
            let tail = self
                .unit
                .output
                .trim_end_matches([' ', '\t', '\x0b', '\x0c']);
            // The first synthetic newline can splice an EOF line comment.
            let separator = if tail.ends_with('\\') { "\n\n" } else { "\n" };
            self.emit(separator, None, at)?;
        }
        Ok(())
    }

    fn line(&mut self, file: &File, line: &Line, branches: &mut Vec<Branch>, depth: usize) -> Step {
        let active = branches.last().is_none_or(|branch| branch.active);
        let directive = line
            .tokens
            .first()
            .filter(|hash| &file.text[hash.span.clone()] == "#");
        if line.invalid {
            let reason = if directive.is_some() {
                CoverageReason::UnsupportedDirective
            } else {
                CoverageReason::UnsupportedSource
            };
            return Err(gap(reason, &file.span(line.span.clone())));
        }
        let (Some(hash), [_, name, args @ ..]) = (directive, line.tokens.as_slice()) else {
            // A line consisting of whitespace, comments and '#' is a null directive.
            if directive.is_some() {
                return Ok(());
            }
            if active {
                return self.source_line(file, line);
            }
            return Ok(());
        };
        let at = file.span(hash.span.start..line.tokens.last().unwrap().span.end);
        let name = &file.text[name.span.clone()];
        if matches!(
            name,
            "if" | "ifdef" | "ifndef" | "elif" | "elifdef" | "elifndef" | "else" | "endif"
        ) {
            return self.branch(file, name, args, at, branches);
        }
        if !active {
            return Ok(());
        }
        match name {
            "include" => self.include(file, args, &at, depth),
            "define" => self.define(file, args, &at),
            "undef" => {
                let tokens = spell(args, &file.text);
                match tokens.as_slice() {
                    [name] if macro_name(name) => {
                        self.macros.remove(*name);
                        if target_macro(name) {
                            self.undefined_target_macros.insert((*name).to_owned());
                        }
                        Ok(())
                    }
                    _ => Err(gap(CoverageReason::UnsupportedMacro, &at)),
                }
            }
            "pragma" if spell(args, &file.text) == ["once"] => {
                self.once.insert(file.path.to_path_buf());
                Ok(())
            }
            _ => Err(gap(CoverageReason::UnsupportedDirective, &at)),
        }
    }

    fn include(&mut self, file: &File, args: &[Token], at: &SourceSpan, depth: usize) -> Step {
        let [Token {
            kind: Kind::HeaderName,
            span: literal,
        }] = args
        else {
            return Err(gap(CoverageReason::UnsupportedInclude, at));
        };
        let site = file.span(literal.clone());
        let text = &file.text[literal.clone()];
        let entry = self
            .provider
            .include_entry(&file.path, text, &self.unit.context.include_roots)
            .map_err(|reason| gap(reason, &site))?;
        self.unit.includes.push(IncludeSite {
            literal: site.clone(),
            target: entry.path.clone(),
        });
        self.file(&entry, &site, depth + 1)
    }

    fn branch(
        &mut self,
        file: &File,
        name: &str,
        args: &[Token],
        at: SourceSpan,
        branches: &mut Vec<Branch>,
    ) -> Step {
        if name == "endif" {
            if !args.is_empty() || branches.pop().is_none() {
                return Err(gap(CoverageReason::InvalidConditional, &at));
            }
            return Ok(());
        }
        let opening = matches!(name, "if" | "ifdef" | "ifndef");
        if opening {
            let parent_active = branches.last().is_none_or(|branch| branch.active);
            branches.push(Branch {
                opening: at.clone(),
                parent_active,
                taken: false,
                active: false,
                saw_else: false,
            });
        }
        let branch = branches
            .last_mut()
            .ok_or_else(|| gap(CoverageReason::InvalidConditional, &at))?;
        if branch.saw_else || name == "else" && !args.is_empty() {
            return Err(gap(CoverageReason::InvalidConditional, &at));
        }
        branch.saw_else = name == "else";
        let (selected, consulted) = if branch.parent_active && !branch.taken {
            if name == "else" {
                (true, None)
            } else {
                self.condition(file, name, args)
                    .ok_or_else(|| gap(CoverageReason::UnsupportedCondition, &at))?
            }
        } else {
            (false, None)
        };
        let outcome = if selected {
            ArmOutcome::Taken
        } else if !branch.parent_active {
            ArmOutcome::Unevaluated
        } else {
            ArmOutcome::Skipped
        };
        branch.active = selected;
        branch.taken |= selected;
        self.unit.arms.push(ConditionalArm {
            directive: at,
            outcome,
            consulted,
        });
        Ok(())
    }

    fn condition(&self, file: &File, directive: &str, args: &[Token]) -> Option<Condition> {
        let tokens = spell(args, &file.text);
        let (negate, expression) = match tokens.as_slice() {
            ["!", rest @ ..] => (true, rest),
            rest => (false, rest),
        };
        let (name, presence, negate) = match (directive, expression) {
            ("ifdef" | "ifndef" | "elifdef" | "elifndef", [name]) if !negate => {
                (*name, true, matches!(directive, "ifndef" | "elifndef"))
            }
            ("if" | "elif", ["defined", "(", name, ")"] | ["defined", name]) => {
                (*name, true, negate)
            }
            ("if" | "elif", [text]) => {
                if let Some(value) = decimal(text) {
                    return Some(((value != 0) ^ negate, None));
                }
                (*text, false, negate)
            }
            _ => return None,
        };
        if !macro_name(name) || self.unknown_target_macro(name) {
            return None;
        }
        let binding = self.macros.get(name);
        if !presence
            && matches!(name, "true" | "false")
            && binding.is_none_or(|binding| binding.body.is_function_like())
        {
            return Some(((name == "true") ^ negate, None));
        }
        let holds = match (binding, presence) {
            (Some(_), true) => true,
            (None, _) => false,
            (
                Some(Macro {
                    body: Body::Number(value),
                    ..
                }),
                false,
            ) => *value != 0,
            (Some(binding), false) if binding.body.is_function_like() => false,
            _ => return None,
        };
        let origin = match binding {
            Some(Macro {
                replacement: Some(replacement),
                ..
            }) => MacroOrigin::Source(replacement.span.clone()),
            Some(_) => MacroOrigin::Configured,
            None => MacroOrigin::Undefined,
        };
        Some((holds ^ negate, Some((name.to_owned(), origin))))
    }

    fn define(&mut self, file: &File, args: &[Token], at: &SourceSpan) -> Step {
        let [identifier, rest @ ..] = args else {
            return Err(gap(CoverageReason::UnsupportedMacro, at));
        };
        let name = &file.text[identifier.span.clone()];
        if !macro_name(name) {
            return Err(gap(CoverageReason::UnsupportedMacro, at));
        }
        let mut value = Body::Unsupported {
            function_like: false,
        };
        let mut body = rest;
        if let [open, ..] = rest {
            if &file.text[open.span.clone()] == "("
                && open.span.start == splice_end(&file.text, identifier.span.end)
            {
                let closing = rest
                    .iter()
                    .position(|token| &file.text[token.span.clone()] == ")")
                    .ok_or_else(|| gap(CoverageReason::UnsupportedMacro, at))?;
                let params = &rest[1..closing];
                if !params.is_empty() {
                    let mut seen = BTreeSet::new();
                    let valid = params.len() % 2 != 0
                        && params.iter().enumerate().all(|(index, token)| {
                            let word = &file.text[token.span.clone()];
                            if index % 2 == 0 {
                                macro_name(word) && seen.insert(word)
                            } else {
                                word == ","
                            }
                        });
                    if !valid {
                        return Err(gap(CoverageReason::UnsupportedMacro, at));
                    }
                }
                body = &rest[closing + 1..];
                value = Self::forward(file, params, body).unwrap_or(Body::Unsupported {
                    function_like: true,
                });
            } else if let [number] = rest {
                if let Some(number) = decimal(&file.text[number.span.clone()]) {
                    value = Body::Number(number);
                }
            }
        }
        if let Some(previous) = self.macros.get(name) {
            if !matches!((&previous.body, &value), (Body::Number(old), Body::Number(new)) if old == new)
            {
                return Err(gap(CoverageReason::UnsupportedMacro, at));
            }
        }
        let bytes = match (body.first(), body.last()) {
            (Some(first), Some(last)) => first.span.start..last.span.end,
            _ => identifier.span.clone(),
        };
        self.macros.insert(
            name.to_owned(),
            Macro {
                body: value,
                replacement: Some(Replacement {
                    file: Arc::clone(&file.text),
                    span: file.span(bytes),
                }),
            },
        );
        Ok(())
    }

    fn forward(file: &File, params: &[Token], body: &[Token]) -> Option<Body> {
        let [parameter] = params else { return None };
        let [qualified @ .., open, substitution, close] = body else {
            return None;
        };
        if qualified.len() < 3
            || qualified.len() % 2 == 0
            || &file.text[open.span.clone()] != "("
            || &file.text[close.span.clone()] != ")"
            || file.text[parameter.span.clone()] != file.text[substitution.span.clone()]
            || file.text[qualified[0].span.start..close.span.end].contains(['\n', '\r'])
        {
            return None;
        }
        let mut names = Vec::new();
        for (index, token) in qualified.iter().enumerate() {
            let text = &file.text[token.span.clone()];
            if index % 2 == 0 {
                if !macro_name(text) || text == &file.text[parameter.span.clone()] {
                    return None;
                }
                names.push(text.to_owned());
            } else if text != "::" {
                return None;
            }
        }
        Some(Body::Forward {
            prefix: qualified[0].span.start..substitution.span.start,
            suffix: substitution.span.end..close.span.end,
            names,
        })
    }

    fn source_line(&mut self, file: &File, line: &Line) -> Step {
        if line.spliced {
            return Err(gap(
                CoverageReason::UnsupportedSource,
                &file.span(line.span.clone()),
            ));
        }
        let mut start = line.span.start;
        let mut tokens = line.tokens.as_slice();
        while let [token, rest @ ..] = tokens {
            tokens = rest;
            let name = &file.text[token.span.clone()];
            if matches!(name, "#" | "##")
                || token.kind == Kind::Identifier
                    && (implementation_macro(name) || self.unknown_target_macro(name))
            {
                return Err(gap(
                    CoverageReason::UnsupportedSource,
                    &file.span(token.span.clone()),
                ));
            }
            if token.kind != Kind::Identifier {
                continue;
            }
            if let Some(binding) = self.macros.get(name) {
                if binding.body.is_function_like()
                    && rest
                        .first()
                        .is_some_and(|next| &file.text[next.span.clone()] != "(")
                {
                    continue;
                }
                let (end, consumed) =
                    self.expand(file, start, token, rest, name, binding.clone())?;
                start = end;
                tokens = &rest[consumed..];
            }
        }
        self.copy(&file.text, file.span(start..line.span.end), None)
    }

    fn expand(
        &mut self,
        file: &File,
        start: usize,
        token: &Token,
        rest: &[Token],
        name: &str,
        binding: Macro,
    ) -> Step<(usize, usize)> {
        let mut argument = None;
        let end = match &binding.body {
            Body::Number(_) => token.span.end,
            Body::Forward { names, .. } => {
                let [open, arg, close, ..] = rest else {
                    return Err(gap(
                        CoverageReason::UnsupportedMacro,
                        &file.span(token.span.clone()),
                    ));
                };
                let arg_name = &file.text[arg.span.clone()];
                if &file.text[open.span.clone()] != "("
                    || &file.text[close.span.clone()] != ")"
                    || arg.kind != Kind::Identifier
                    || implementation_macro(arg_name)
                    || self.unknown_target_macro(arg_name)
                    || self.macros.contains_key(arg_name)
                    || names.iter().any(|name| {
                        self.macros.contains_key(name) || self.unknown_target_macro(name)
                    })
                {
                    return Err(gap(
                        CoverageReason::UnsupportedMacro,
                        &file.span(token.span.clone()),
                    ));
                }
                argument = Some(arg.span.clone());
                close.span.end
            }
            Body::Unsupported { .. } => {
                return Err(gap(
                    CoverageReason::UnsupportedMacro,
                    &file.span(token.span.clone()),
                ))
            }
        };
        let invocation = file.span(token.span.start..end);
        if self.unit.stats.expansions >= self.limits.expansions {
            return Err(gap(CoverageReason::ExpansionLimit, &invocation));
        }
        self.unit.stats.expansions += 1;
        let expansion = Arc::new(Expansion {
            name: name.to_owned(),
            invocation: invocation.clone(),
            replacement: binding
                .replacement
                .as_ref()
                .map(|replacement| replacement.span.clone()),
        });
        self.copy(&file.text, file.span(start..token.span.start), None)?;
        self.emit(" ", None, &invocation)?;
        let consumed = match (binding.body, binding.replacement, argument) {
            (Body::Number(_), Some(replacement), _) => {
                self.copy(&replacement.file, replacement.span, Some(expansion))?;
                0
            }
            (Body::Number(value), None, _) => {
                self.emit(
                    &value.to_string(),
                    Some(Origin {
                        spelling: None,
                        expansion: Some(expansion),
                    }),
                    &invocation,
                )?;
                0
            }
            (Body::Forward { prefix, suffix, .. }, Some(replacement), Some(argument)) => {
                let piece = |bytes| SourceSpan {
                    path: Arc::clone(&replacement.span.path),
                    bytes,
                };
                self.copy(
                    &replacement.file,
                    piece(prefix),
                    Some(Arc::clone(&expansion)),
                )?;
                self.copy(
                    &file.text,
                    file.span(argument),
                    Some(Arc::clone(&expansion)),
                )?;
                self.copy(&replacement.file, piece(suffix), Some(expansion))?;
                3
            }
            _ => unreachable!("supported macro variants have a matching spelling"),
        };
        self.emit(" ", None, &invocation)?;
        Ok((end, consumed))
    }

    fn copy(&mut self, text: &str, span: SourceSpan, expansion: Option<Arc<Expansion>>) -> Step {
        self.emit(
            &text[span.bytes.clone()],
            Some(Origin {
                spelling: Some(span.clone()),
                expansion,
            }),
            &span,
        )
    }

    fn emit(&mut self, text: &str, origin: Option<Origin>, at: &SourceSpan) -> Step {
        let start = self.unit.output.len();
        if text.len() > self.limits.output_bytes - start {
            return Err(gap(CoverageReason::OutputByteLimit, at));
        }
        if !text.is_empty() {
            self.unit.output.push_str(text);
            if let Some(origin) = origin {
                self.unit
                    .origins
                    .push(start..self.unit.output.len(), origin);
            }
        }
        Ok(())
    }
}
