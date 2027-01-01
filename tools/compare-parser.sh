#!/usr/bin/env bash
# Run from the repository root. Keep Pathologist out of the product workspace.
set -euo pipefail
revision=306f0cb4e991e49a17d4a0d3f30e7cff5dfb7325
upstream=${1:?Usage: bash tools/compare-parser.sh /path/to/pathologist}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/source"
git -C "$upstream" archive "$revision" | tar -x -C "$work/source"
cargo build --locked --manifest-path "$work/source/Cargo.toml" --target-dir "$work/reference" -p trace-cxx
rustc --edition=2021 tools/reference_probe.rs \
    --extern "trace_cxx=$work/reference/debug/libtrace_cxx.rlib" \
    -L "dependency=$work/reference/debug/deps" -o "$work/probe"
cargo run --locked --example parser_probe > "$work/raw.txt"
"$work/probe" > "$work/reference.txt"
# Both runners assert expected error and rewrite differences independently.
# All node kinds and byte ranges must match, including the abstention case.
cut -d ' ' -f1-3 "$work/raw.txt" > "$work/raw-spans"
cut -d ' ' -f1-3 "$work/reference.txt" > "$work/reference-spans"
diff -u "$work/raw-spans" "$work/reference-spans"
printf 'SlopJeger\n'
cat "$work/raw.txt"
printf 'Pathologist %s\n' "$revision"
cat "$work/reference.txt"
