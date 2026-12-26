use slopjeger_core::frontend::{parse_cpp, LineMap};
use std::path::Path;

#[test]
fn original_bytes_survive_parser_reuse() {
    let broken = parse_cpp(b"int f() { return + ; }").unwrap();
    assert!(broken.root_node().has_error());
    let source = "// π\r\ntemplate<class T> T id(T x) { return x; }";
    let tree = parse_cpp(source.as_bytes()).unwrap();
    let root = tree.root_node();
    assert!(!root.has_error());
    let item = root.named_child(1).unwrap();
    assert_eq!(item.kind(), "template_declaration");
    assert_eq!(&source[item.byte_range()], source.lines().nth(1).unwrap());
}

#[test]
fn recovery_keeps_a_valid_sibling() {
    let source = "int bad() { return + ; }\nvoid ok() {}";
    let tree = parse_cpp(source.as_bytes()).unwrap();
    let root = tree.root_node();
    assert!(root.has_error());
    let sibling = root.named_child(1).unwrap();
    assert!(!sibling.has_error());
    assert_eq!(&source[sibling.byte_range()], "void ok() {}");
}

#[test]
fn spelling_and_invocation_are_separate() {
    let mut map = LineMap::default();
    let header = map.intern_file(Path::new("api.hpp"));
    let caller = map.intern_file(Path::new("main.cpp"));
    let name = map.intern_macro("READ");
    assert_eq!(name, map.intern_macro("READ"));
    map.push_expansion(4, header, 3, 9, caller, 8, 2, 42, name)
        .unwrap();
    map.push(9, caller, 8, 8).unwrap();
    assert!(map.lookup(3).is_none());
    let token = map.lookup(8).unwrap();
    assert_eq!(map.path_of(token), Some(Path::new("api.hpp")));
    assert_eq!(map.expansion_path_of(token), Some(Path::new("main.cpp")));
    assert_eq!(map.expansion_macro_of(token), Some("READ"));
    assert_eq!(
        (
            token.line,
            token.col,
            token.expansion_line,
            token.expansion_col
        ),
        (3, 9, 8, 2)
    );
    let plain = map.lookup(9).unwrap();
    assert_eq!(map.path_of(plain), Some(Path::new("main.cpp")));
    assert_eq!(map.expansion_path_of(plain), None);
    assert_eq!(map.expansion_macro_of(plain), None);
}

#[test]
fn rejected_mappings_leave_the_index_intact() {
    use slopjeger_core::frontend::MapError;
    let mut map = LineMap::default();
    let file = map.intern_file(Path::new("main.cpp"));
    map.push(9, file, 3, 2).unwrap();
    assert_eq!(map.push(8, file, 2, 1), Err(MapError::UnorderedOffset));
    assert_eq!(map.push(10, 42, 2, 1), Err(MapError::UnknownFile));
    assert_eq!(
        map.push_expansion(11, file, 2, 1, file, 1, 1, 7, 42),
        Err(MapError::UnknownMacro)
    );
    assert!(map.lookup(8).is_none());
    assert_eq!(map.lookup(11).unwrap().output_offset, 9);
}
