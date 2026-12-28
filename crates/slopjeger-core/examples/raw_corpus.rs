//! Raw grammar calibration only. The harness provides a pinned, ordered file list.
use slopjeger_core::frontend::parse_cpp;
use std::{env, fs, io};

fn main() -> io::Result<()> {
    let mut files = 0;
    let mut bytes = 0;
    let mut lines = 0;
    let mut errors = 0;
    for path in env::args_os().skip(1) {
        let source = fs::read(path)?;
        let tree = parse_cpp(&source).expect("raw parser unavailable");
        files += 1;
        bytes += source.len();
        lines += source.split_inclusive(|&b| b == b'\n').count();
        errors += usize::from(tree.root_node().has_error());
    }
    assert!(files > 0, "expected C++ source paths");
    println!("files={files} bytes={bytes} lines={lines} trees_with_errors={errors}");
    Ok(())
}
