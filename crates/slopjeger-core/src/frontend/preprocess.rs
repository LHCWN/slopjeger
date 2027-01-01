//! Bounded preprocessing for semantic consumers. Each run starts with fresh
//! macro state and opens files only through the supplied snapshot inventory.
mod lexer;
mod origin;
mod standard;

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
use std::sync::{Arc, Mutex};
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

/// A resolved literal include from a confirmed active directive.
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
    ModeledStandardHeader,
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
    gaps: Vec<CoverageGap>,
    modeled_headers: BTreeMap<&'static str, usize>,
    output: String,
    origins: Origins,
    sources: BTreeMap<Arc<Path>, Arc<str>>,
    entry_conditionals: Vec<Range<usize>>,
}

impl TranslationUnit {
    /// True when the supported preprocessing pass reached the end of the unit.
    pub fn is_complete(&self) -> bool {
        self.gaps.is_empty()
    }

    pub fn coverage_gap(&self) -> Option<&CoverageGap> {
        self.gaps.first()
    }

    pub(crate) fn coverage_gaps(&self) -> &[CoverageGap] {
        &self.gaps
    }

    pub(crate) fn modeled_header_before(&self, name: &str, offset: usize) -> bool {
        self.modeled_headers
            .get(name)
            .is_some_and(|start| *start <= offset)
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

    pub(crate) fn parse_recovered(&self) -> Option<Tree> {
        parse_cpp(self.output.as_bytes())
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
    angle_search: Option<AngleSearch<'a>>,
}

type IncludeResult = Result<SourceEntry, CoverageReason>;

struct AngleSearch<'a> {
    roots: &'a [PathBuf],
    resolved: Mutex<BTreeMap<String, IncludeResult>>,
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
            angle_search: None,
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

    pub(crate) fn share_angle_search(mut self, context: &'a Context) -> Self {
        self.angle_search = Some(AngleSearch {
            roots: &context.include_roots,
            resolved: Mutex::default(),
        });
        self
    }

    fn include_entry(&self, from: &Path, literal: &str, roots: &[PathBuf]) -> IncludeResult {
        // Angle includes use the same search order across entries. Only share
        // the chosen path (or gap). Preprocessing and origins stay per entry.
        if let Some(search) = self.angle_search.as_ref().filter(|search| {
            literal.starts_with('<') && literal.len() <= 1024 && roots == search.roots
        }) {
            let mut resolved = search.resolved.lock().unwrap();
            if let Some(result) = resolved.get(literal) {
                return result.clone();
            }
            let result = self.resolve_entry(from, literal, roots);
            if resolved.len() < 4096 {
                resolved.insert(literal.to_owned(), result.clone());
            }
            return result;
        }
        self.resolve_entry(from, literal, roots)
    }

    fn resolve_entry(&self, from: &Path, literal: &str, roots: &[PathBuf]) -> IncludeResult {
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
                        None => {
                            let allowed = if source_extension(path, extensions)
                                || self.snapshot.is_mount_path(path)
                            {
                                extensions
                            } else {
                                &[]
                            };
                            match self.snapshot.context_path(path, exclusions, allowed)? {
                                Some(ContextPath::File(entry)) => Some(*entry),
                                _ => None,
                            }
                        }
                    };
                    Ok(found.is_some())
                },
                |path| {
                    if self.snapshot.is_mount_path(path) && path.components().count() <= 2 {
                        return Err(io::Error::new(
                            io::ErrorKind::Unsupported,
                            "include path leaves the external include root",
                        ));
                    }
                    Ok(matches!(probe(path)?, Some(ContextPath::Directory)))
                },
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
        self.run_entry(entry, context, limits, None, false)
    }

    pub(crate) fn run_with_entry(
        &self,
        entry: &Path,
        context: &Context,
        limits: Limits,
        text: &str,
    ) -> TranslationUnit {
        self.run_entry(entry, context, limits, Some(text), true)
    }

    fn run_entry(
        &self,
        entry: &Path,
        context: &Context,
        limits: Limits,
        text: Option<&str>,
        recover: bool,
    ) -> TranslationUnit {
        let entry = relative_path(entry).unwrap_or_else(|_| entry.to_owned());
        let sources = text
            .into_iter()
            .map(|text| (Arc::from(entry.as_path()), Arc::from(text)))
            .collect();
        let mut run = Run {
            provider: self,
            limits,
            recover,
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
            undefined_macros: BTreeSet::new(),
            uncertain_macros: BTreeSet::new(),
            skipped_macro_inputs: false,
            once: BTreeSet::new(),
            include_guards: BTreeMap::new(),
            unit: TranslationUnit {
                entry: entry.clone(),
                context: context.clone(),
                includes: Vec::new(),
                arms: Vec::new(),
                stats: Stats::default(),
                gaps: Vec::new(),
                modeled_headers: BTreeMap::new(),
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
        if let Err(gap) = self
            .files
            .get(entry.as_path())
            .ok_or_else(|| gap(CoverageReason::MissingEntry, &at))
            .and_then(|entry| run.file(entry, &at, 0))
        {
            run.record_gap(gap);
        }
        run.unit.stats.output_bytes = run.unit.output.len();
        run.unit
    }
}

struct Run<'a, 'b> {
    provider: &'a Preprocessor<'b>,
    limits: Limits,
    recover: bool,
    macros: BTreeMap<String, Macro>,
    undefined_macros: BTreeSet<String>,
    uncertain_macros: BTreeSet<String>,
    skipped_macro_inputs: bool,
    once: BTreeSet<PathBuf>,
    include_guards: BTreeMap<PathBuf, String>,
    unit: TranslationUnit,
}

struct File {
    path: Arc<Path>,
    text: Arc<str>,
}

#[derive(Default)]
struct IncludeGuard<'a> {
    name: Option<&'a str>,
    opening_lines: u8,
}

impl<'a> IncludeGuard<'a> {
    fn observe(&mut self, line: &Line, source: &'a str, nesting: usize) {
        if line.tokens.is_empty() {
            return;
        }
        if self.opening_lines < 2 {
            let words = spell(&line.tokens, source);
            self.name = match (self.opening_lines, words.as_slice()) {
                (0, ["#", "ifndef", name]) if macro_name(name) => Some(name),
                (1, ["#", "define", name, ..]) if self.name == Some(*name) => self.name,
                _ => None,
            };
            self.opening_lines += 1;
        } else if nesting == 0
            || nesting == 1
                && matches!(line.tokens.as_slice(), [first, keyword, ..]
                    if first.is_directive_marker(source)
                        && matches!(keyword.spelling(source).as_ref(), "else" | "elif" | "elifdef" | "elifndef"))
        {
            self.name = None;
        }
    }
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
    activity: Activity,
    remaining: Activity,
    saw_else: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Activity {
    Active,
    Inactive,
    Possible,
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
    fn record_gap(&mut self, gap: CoverageGap) {
        // Keep the first gaps in source order. A later I/O failure must still
        // reach the caller as an operational error.
        let first_read_failure = gap.reason == CoverageReason::ReadFailed
            && !self
                .unit
                .gaps
                .iter()
                .any(|existing| existing.reason == CoverageReason::ReadFailed);
        if (self.unit.gaps.len() < 64 || first_read_failure) && !self.unit.gaps.contains(&gap) {
            self.unit.gaps.push(gap);
        }
    }

    fn unknown_target_macro(&self, name: &str) -> bool {
        target_macro(name)
            && !self.macros.contains_key(name)
            && !self.undefined_macros.contains(name)
    }

    fn forget_macro_inputs(&mut self) {
        self.macros.clear();
        self.undefined_macros.clear();
        self.uncertain_macros.clear();
        self.skipped_macro_inputs = true;
    }

    fn invalidate_macro_effects(&mut self, directive: &str, args: &[Token], source: &str) {
        let affected = match (directive, args) {
            ("include" | "include_next" | "import", _) => None,
            ("define" | "undef", args) => {
                args.first().map(|name| name.spelling(source).into_owned())
            }
            ("pragma", [operation, operands @ ..]) if operation.spelling(source) == "pop_macro" => {
                match operands {
                    [open, name, close]
                        if open.spelling(source) == "(" && close.spelling(source) == ")" =>
                    {
                        name.spelling(source)
                            .strip_prefix('"')
                            .and_then(|quoted| quoted.strip_suffix('"'))
                            .map(str::to_owned)
                    }
                    _ => None,
                }
            }
            // Saving a binding with push_macro leaves the active binding in place.
            _ => return,
        };
        if let Some(name) = affected.filter(|name| macro_name(name)) {
            self.macros.remove(&name);
            self.undefined_macros.remove(&name);
            self.uncertain_macros.insert(name);
        } else {
            self.forget_macro_inputs();
        }
    }

    fn file(&mut self, entry: &SourceEntry, at: &SourceSpan, depth: usize) -> Step {
        let path = entry.path.as_path();
        if self.once.contains(path)
            || self
                .include_guards
                .get(path)
                .is_some_and(|name| self.macros.contains_key(name))
        {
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
        let mut include_guard = IncludeGuard::default();
        let mut lexer = Lexer::new(&file.text);
        let mut scratch = Vec::new();
        while let Some(line) = lexer.next_line(scratch) {
            if self.recover && depth > 0 {
                include_guard.observe(&line, &file.text, branches.len());
            }
            let entry_opening =
                (depth == 0 && branches.len() == 1).then(|| branches[0].opening.bytes.start);
            let before = self.unit.output.len();
            if let Err(gap) = self.line(&file, &line, &mut branches, depth) {
                if !self.recover || matches!(gap.reason, CoverageReason::OutputByteLimit) {
                    return Err(gap);
                }
                self.record_gap(gap);
                // A failed line or include can have emitted a partial token
                // sequence. Keep source lines as written and drop the partial expansion.
                self.unit.output.truncate(before);
                self.unit.origins.truncate(before);
                let directive = line
                    .tokens
                    .first()
                    .is_some_and(|token| token.is_directive_marker(&file.text));
                if !directive
                    && branches
                        .last()
                        .is_none_or(|branch| branch.activity == Activity::Active)
                {
                    self.copy(&file.text, file.span(line.span.clone()), None)?;
                }
            }
            if let Some(start) = entry_opening.filter(|_| branches.is_empty()) {
                self.unit.entry_conditionals.push(start..line.span.end);
            }
            scratch = line.tokens;
        }
        if let Some(branch) = branches.first() {
            let gap = gap(CoverageReason::InvalidConditional, &branch.opening);
            if !self.recover {
                return Err(gap);
            }
            self.record_gap(gap);
            if depth == 0 {
                self.unit
                    .entry_conditionals
                    .push(branch.opening.bytes.start..file.text.len());
            }
        } else if let Some(name) = include_guard
            .name
            .filter(|_| include_guard.opening_lines == 2)
        {
            self.include_guards.insert(path.to_owned(), name.to_owned());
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
        let activity = branches
            .last()
            .map_or(Activity::Active, |branch| branch.activity);
        let directive = line
            .tokens
            .first()
            .filter(|hash| hash.is_directive_marker(&file.text));
        let (Some(hash), [_, name, args @ ..]) = (directive, line.tokens.as_slice()) else {
            // A line consisting of whitespace, comments and '#' is a null directive.
            if directive.is_some() {
                return Ok(());
            }
            if activity == Activity::Active {
                if line.invalid {
                    return Err(gap(
                        CoverageReason::UnsupportedSource,
                        &file.span(line.span.clone()),
                    ));
                }
                return self.source_line(file, line);
            }
            return Ok(());
        };
        let at = file.span(hash.span.start..line.tokens.last().unwrap().span.end);
        let name = name.spelling(&file.text);
        let name = name.as_ref();
        if matches!(
            name,
            "if" | "ifdef" | "ifndef" | "elif" | "elifdef" | "elifndef" | "else" | "endif"
        ) {
            if line.invalid && !self.recover {
                return Err(gap(CoverageReason::UnsupportedDirective, &at));
            }
            return self.branch(file, name, (!line.invalid).then_some(args), at, branches);
        }
        if activity != Activity::Active {
            if activity == Activity::Possible {
                self.invalidate_macro_effects(name, args, &file.text);
            }
            return Ok(());
        }
        let result = if line.invalid {
            Err(gap(CoverageReason::UnsupportedDirective, &at))
        } else {
            match name {
                "include" => self.include(file, args, &at, depth),
                "define" => self.define(file, args, &at),
                "undef" => {
                    let tokens = spell(args, &file.text);
                    match tokens.as_slice() {
                        [name] if macro_name(name) => {
                            self.macros.remove(*name);
                            self.uncertain_macros.remove(*name);
                            if self.skipped_macro_inputs || target_macro(name) {
                                self.undefined_macros.insert((*name).to_owned());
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
                // GCC's system-header marker changes diagnostic handling. Keep
                // processing the declarations and macros in the header.
                "pragma" if spell(args, &file.text) == ["GCC", "system_header"] => Ok(()),
                _ => Err(gap(CoverageReason::UnsupportedDirective, &at)),
            }
        };
        if self.recover && result.is_err() {
            self.invalidate_macro_effects(name, args, &file.text);
        }
        result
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
            .include_entry(&file.path, text, &self.unit.context.include_roots);
        if self.recover
            && match &entry {
                Ok(entry) => self.provider.snapshot.is_mount_path(&entry.path),
                Err(reason) => *reason == CoverageReason::MissingInclude,
            }
        {
            if let Some(header) = standard::standard_header(text) {
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    self.unit.modeled_headers.entry(header)
                {
                    entry.insert(self.unit.output.len());
                    self.record_gap(gap(CoverageReason::ModeledStandardHeader, &site));
                }
                self.forget_macro_inputs();
                return Ok(());
            }
        }
        let entry = entry.map_err(|reason| gap(reason, &site))?;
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
        args: Option<&[Token]>,
        at: SourceSpan,
        branches: &mut Vec<Branch>,
    ) -> Step {
        if name == "endif" {
            if branches.pop().is_none() || !args.is_some_and(<[Token]>::is_empty) {
                return Err(gap(CoverageReason::InvalidConditional, &at));
            }
            return Ok(());
        }
        if matches!(name, "if" | "ifdef" | "ifndef") {
            branches.push(Branch {
                opening: at.clone(),
                activity: Activity::Inactive,
                remaining: branches
                    .last()
                    .map_or(Activity::Active, |branch| branch.activity),
                saw_else: false,
            });
        }
        let branch = branches
            .last_mut()
            .ok_or_else(|| gap(CoverageReason::InvalidConditional, &at))?;
        if branch.saw_else || name == "else" && !args.is_some_and(<[Token]>::is_empty) {
            if branch.remaining == Activity::Active {
                branch.remaining = Activity::Possible;
            }
            branch.activity = branch.remaining;
            return Err(gap(CoverageReason::InvalidConditional, &at));
        }
        branch.saw_else = name == "else";
        let (selected, consulted) = if branch.remaining == Activity::Inactive {
            (Some(false), None)
        } else if name == "else" {
            (Some(true), None)
        } else {
            match args.and_then(|args| self.condition(file, name, args)) {
                Some((selected, consulted)) => (Some(selected), consulted),
                None if self.recover => {
                    if branch.remaining == Activity::Active {
                        self.record_gap(gap(CoverageReason::UnsupportedCondition, &at));
                    }
                    (None, None)
                }
                None => return Err(gap(CoverageReason::UnsupportedCondition, &at)),
            }
        };
        // Even when the enclosing arm is possible, a false condition rules out
        // this arm and a true condition rules out the remaining alternatives.
        branch.activity = match selected {
            Some(true) => std::mem::replace(&mut branch.remaining, Activity::Inactive),
            Some(false) => Activity::Inactive,
            None => {
                branch.remaining = Activity::Possible;
                Activity::Possible
            }
        };
        let outcome = match branch.activity {
            Activity::Active => ArmOutcome::Taken,
            Activity::Inactive => ArmOutcome::Skipped,
            Activity::Possible => ArmOutcome::Unevaluated,
        };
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
        if !macro_name(name)
            || self.uncertain_macros.contains(name)
            || self.unknown_target_macro(name)
            || self.skipped_macro_inputs
                && !self.macros.contains_key(name)
                && !self.undefined_macros.contains(name)
        {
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
        self.uncertain_macros.remove(name);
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
