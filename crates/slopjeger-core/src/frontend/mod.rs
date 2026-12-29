// Adapted from Pathologist, copyright (c) 2024 trace contributors.
// See LICENSE-Pathologist and THIRD_PARTY.md.
mod line_map;
pub mod lookup;
pub mod preprocess;
pub use line_map::{LineMap, LineMapEntry, MapError};
use std::cell::RefCell;
use tree_sitter::{Parser, Tree};

thread_local! {
    static PARSER_CPP: RefCell<Parser> = RefCell::new(make_parser());
}

fn make_parser() -> Parser {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_cpp::LANGUAGE.into())
        .expect("failed to set C++ language");
    parser
}

/// Parse original bytes without preprocessing or caching previous trees.
pub fn parse_cpp(source: &[u8]) -> Option<Tree> {
    PARSER_CPP.with(|slot| {
        let mut parser = slot.borrow_mut();
        let tree = parser.parse(source, None);
        parser.reset();
        tree
    })
}

pub(crate) fn descendants(
    node: tree_sitter::Node<'_>,
) -> impl Iterator<Item = tree_sitter::Node<'_>> {
    let mut cursor = node.walk();
    let mut current = Some(node);
    std::iter::from_fn(move || {
        let next = current?;
        current = if cursor.goto_first_child() {
            Some(cursor.node())
        } else {
            loop {
                if cursor.node() == node {
                    break None;
                }
                if cursor.goto_next_sibling() {
                    break Some(cursor.node());
                }
                cursor.goto_parent();
            }
        };
        Some(next)
    })
}
