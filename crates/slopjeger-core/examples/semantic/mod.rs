//! M0.3 experiment for a closed, two-file C++ subset. No general C++ lookup.
use slopjeger_core::{
    dependencies::{IncludeGraph, Target},
    frontend::parse_cpp,
};
use std::{
    collections::BTreeMap,
    ops::Range,
    path::{Path, PathBuf},
};
use tree_sitter::{Node, Tree};

#[derive(Debug, PartialEq, Eq)]
pub enum Unknown {
    MissingHeader,
    Unsupported,
    UnresolvedArgument,
    NoCandidate,
    Ambiguous,
    Unmodeled,
}

type Result<T> = std::result::Result<T, Unknown>;
use Unknown::Unsupported;

#[derive(Debug, PartialEq, Eq)]
pub enum Contract {
    ZeroIsSuccess,
    ExpectedLike,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Evidence {
    pub caller: PathBuf,
    pub include: Range<usize>,
    pub header: PathBuf,
    pub invocation: Range<usize>,
    pub spelling: Range<usize>,
    pub declaration: Range<usize>,
    pub signature: String,
    pub contract: Contract,
}

fn tree(source: &str) -> Result<Tree> {
    parse_cpp(source.as_bytes())
        .filter(|t| !t.root_node().has_error())
        .ok_or(Unsupported)
}

fn field<'a>(node: Node<'a>, name: &str) -> Result<Node<'a>> {
    node.child_by_field_name(name).ok_or(Unsupported)
}

fn children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|n| n.kind() != "comment")
        .collect()
}

fn only<'a>(node: Node<'a>, kind: &str) -> Result<Node<'a>> {
    match children(node).as_slice() {
        [child] if child.kind() == kind => Ok(*child),
        _ => Err(Unsupported),
    }
}

#[derive(Debug)]
struct Candidate<'s> {
    qualified: String,
    parameter: &'s str,
    second: Option<&'s str>,
    returns: &'s str,
    declaration: Range<usize>,
}

impl Candidate<'_> {
    // Adapted from Pathologist trace-ir/src/symbol.rs, Function::takes_argument_count.
    // Copyright (c) 2024 trace contributors. See LICENSE-Pathologist.
    fn accepts_one(params: &[Node<'_>]) -> bool {
        let declared = params.len();
        let defaults = params
            .iter()
            .rev()
            .take_while(|p| p.kind() == "optional_parameter_declaration")
            .count();
        let count = 1;
        count >= declared.saturating_sub(defaults) && count <= declared
    }

    // Model identity includes namespace, every parameter and the declared result.
    fn model(&self) -> Result<Contract> {
        match (
            self.qualified.as_str(),
            self.parameter,
            self.second,
            self.returns,
        ) {
            ("io::open", "const char*", None, "int") => Ok(Contract::ZeroIsSuccess),
            ("io::open", "Path const&", Some("int"), "Result") => Ok(Contract::ExpectedLike),
            _ => Err(Unknown::Unmodeled),
        }
    }
}

fn declarations<'s>(
    header: &'s str,
    namespace: Node<'_>,
    candidates: &mut Vec<Candidate<'s>>,
) -> Result<()> {
    let scope = &header[field(namespace, "name")?.byte_range()];
    for decl in children(field(namespace, "body")?) {
        if decl.kind() != "declaration" || children(decl).len() != 2 {
            return Err(Unsupported);
        }
        let function = field(decl, "declarator")?;
        let name = field(function, "declarator")?;
        let list = field(function, "parameters")?;
        if function.kind() != "function_declarator"
            || name.kind() != "identifier"
            || header[list.byte_range()].contains("...")
        {
            return Err(Unsupported);
        }
        let params = children(list);
        let (first, second) = match params.as_slice() {
            [first] => (first, None),
            [first, second] if matches!(&header[second.byte_range()], "int" | "int = 0") => {
                (first, Some("int"))
            }
            _ => return Err(Unsupported),
        };
        let parameter = &header[first.byte_range()];
        if !matches!(parameter, "Path const&" | "const char*") {
            return Err(Unsupported);
        }
        if Candidate::accepts_one(&params) {
            candidates.push(Candidate {
                qualified: format!("{scope}::{}", &header[name.byte_range()]),
                parameter,
                second,
                returns: &header[field(decl, "type")?.byte_range()],
                declaration: decl.byte_range(),
            });
        }
    }
    Ok(())
}

// Substitute only a complete identifier argument in a qualified forwarding call.
// The two editable ranges come from original trees, never from the synthetic wrapper.
fn expand(
    header: &str,
    definition: Node<'_>,
    caller: &str,
    call: Node<'_>,
) -> Result<(String, Range<usize>)> {
    let macro_name = &header[field(definition, "name")?.byte_range()];
    if &caller[field(call, "function")?.byte_range()] != macro_name {
        return Err(Unsupported);
    }
    let parameters = field(definition, "parameters")?;
    let formal = only(parameters, "identifier")?;
    if header[parameters.byte_range()].contains("...") {
        return Err(Unsupported);
    }
    let actual = only(field(call, "arguments")?, "identifier")?;
    let value = field(definition, "value")?;
    let replacement = header[value.byte_range()].trim_end();
    let callee = replacement
        .strip_suffix(&format!("({})", &header[formal.byte_range()]))
        .ok_or(Unsupported)?;
    // A formal reused in the callee would require additional substitutions.
    if callee
        .split("::")
        .any(|name| name == &header[formal.byte_range()])
    {
        return Err(Unsupported);
    }
    let expanded = format!(
        "void probe() {{ {callee}({}); }}",
        &caller[actual.byte_range()]
    );
    let parsed = tree(&expanded)?;
    let function = only(parsed.root_node(), "function_definition")?;
    let stmt = only(field(function, "body")?, "expression_statement")?;
    let expanded_call = only(stmt, "call_expression")?;
    let target = field(expanded_call, "function")?;
    if target.kind() != "qualified_identifier" || &expanded[target.byte_range()] != callee {
        return Err(Unsupported);
    }
    Ok((
        callee.to_owned(),
        value.start_byte()..value.start_byte() + replacement.len(),
    ))
}

pub fn analyze(files: &BTreeMap<PathBuf, &[u8]>, entry: &Path) -> Result<Evidence> {
    let graph = IncludeGraph::build(files, &[]);
    let [include] = graph.includes(entry).ok_or(Unsupported)? else {
        return Err(Unsupported);
    };
    let path = match &include.target {
        Target::Resolved(path) => path,
        Target::Missing => return Err(Unknown::MissingHeader),
        _ => return Err(Unsupported),
    };
    let caller = std::str::from_utf8(files[entry]).map_err(|_| Unsupported)?;
    let header = std::str::from_utf8(files[path]).map_err(|_| Unsupported)?;
    let raw = tree(caller)?;
    let nodes = children(raw.root_node());
    let [directive, function] = nodes.as_slice() else {
        return Err(Unsupported);
    };
    if directive.kind() != "preproc_include" || function.kind() != "function_definition" {
        return Err(Unsupported);
    }
    let stmt = only(field(*function, "body")?, "expression_statement")?;
    let call = only(stmt, "call_expression")?;
    let arg = only(field(call, "arguments")?, "identifier")?;
    let params = field(field(*function, "declarator")?, "parameters")?;
    let param = only(params, "parameter_declaration")?;
    let mut binding = field(param, "declarator")?;
    while matches!(
        binding.kind(),
        "reference_declarator" | "pointer_declarator"
    ) {
        binding = binding.named_child(0).ok_or(Unsupported)?;
    }
    if binding.kind() != "identifier" || caller[binding.byte_range()] != caller[arg.byte_range()] {
        return Err(Unknown::UnresolvedArgument);
    }
    let ty = caller[param.start_byte()..binding.start_byte()].trim();
    if !matches!(ty, "Path const&" | "const char*") {
        return Err(Unknown::UnresolvedArgument);
    }

    let api = tree(header)?;
    let items = children(api.root_node());
    // This probe knows only two declared, conversion-free record types.
    let [path_type, result_type, namespaces @ .., definition] = items.as_slice() else {
        return Err(Unsupported);
    };
    if &header[path_type.byte_range()] != "struct Path {}"
        || &header[result_type.byte_range()] != "struct Result {}"
        || definition.kind() != "preproc_function_def"
    {
        return Err(Unsupported);
    }
    let mut candidates = Vec::new();
    for item in namespaces {
        if item.kind() != "namespace_definition" {
            return Err(Unsupported);
        }
        declarations(header, *item, &mut candidates)?;
    }
    let (qualified, spelling) = expand(header, *definition, caller, call)?;
    candidates.retain(|c| c.qualified == qualified && c.parameter == ty);
    let selected = match candidates.as_slice() {
        [] => return Err(Unknown::NoCandidate),
        [one] => one,
        _ => return Err(Unknown::Ambiguous),
    };
    let contract = selected.model()?;
    Ok(Evidence {
        caller: entry.to_owned(),
        include: include.spelling.clone(),
        header: path.clone(),
        invocation: call.byte_range(),
        spelling,
        declaration: selected.declaration.clone(),
        signature: format!(
            "{}({}{}) -> {}",
            selected.qualified,
            selected.parameter,
            selected.second.map_or(String::new(), |s| format!(", {s}")),
            selected.returns
        ),
        contract,
    })
}
