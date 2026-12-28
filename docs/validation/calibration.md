# M0 calibration

[M0 evidence](M0.md) · [Corpus manifest](../../benchmarks/corpora.toml) · [Harness](../../benchmarks/calibrate.py)

## Reproduction

On Linux with Python 3.11+, GNU time, Git and Rust, run the following from the project root. The local LLVM clone must contain the manifest revision. No checkout change is needed.

```sh
python3 benchmarks/calibrate.py /path/to/llvm-project
```

Reference machine: Ryzen 7 8845HS, 8 cores / 16 threads, 30.7 GiB visible RAM, Linux x86-64 under WSL2, rustc 1.95.0. Release builds, one worker, one warm-up and 25 fresh processes per scenario. OS file cache warm, no persistent application cache. Wall time includes GNU time, process startup and output capture. Peak RSS is the maximum child measurement. Each run required identical stdout to its warm-up.

| Workload | Median | p95 | Peak RSS |
| --- | ---: | ---: | ---: |
| Raw parser, nine cases | 3.159 ms | 4.014 ms | 4,864 KiB |
| Semantic probe, two selections and two abstentions | 3.947 ms | 4.626 ms | 4,224 KiB |
| LLVM Support raw parsing including file reads | 587.909 ms | 977.156 ms | 94,968 KiB |

The [raw corpus runner](../../crates/slopjeger-core/examples/raw_corpus.rs) processed all 174 tracked C++ implementation files, 3,940,381 bytes and 86,151 physical lines. Median throughput was about 146,540 lines/s. **50 trees contained parser errors**. The other 124 were syntactically clean according to Tree-sitter. Inspect representative error regions before promoting any syntax rule. This workload measures parsing only. The two small probes perform different work and their timing difference cannot estimate semantic overhead.

## Initial decisions

- Support Linux x86-64 and Windows x86-64 MSVC. Use GoogleTest assertions for the first test rules. Keep custom status conventions explicit and inference advisory.
- Start M1a with a 4,000,000-byte per-file limit and a single parser worker. Count larger files as skipped. Exclude generated, build and vendor paths in the pilot configuration. Preserve the [provisional targets](benchmarks.md) until a full CLI run measures discovery and rule costs.
- Use the semantic fixture’s two result contracts as a mixed-strategy negative control. No inference from a cohort that small. For the first architecture policy forbid direct production dependencies on test-only components, with shared support explicitly classified separately.
- Develop against the pinned LLVM Support subset. Reserve the fmt and spdlog public headers for held-out review. Apply the same byte cap and exclude bundled fmt from spdlog. Hold-outs were not used for tuning. Expand the evaluation set before claiming precision for test or project rules.
