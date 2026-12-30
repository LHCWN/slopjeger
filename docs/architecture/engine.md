# Engine and workspace

[Documentation](../README.md)

## Rust workspace

Use two product crates. The existing core houses all copied source. Add the CLI at M1a.

```text
Cargo.toml
crates/
  slopjeger-core/
    LICENSE-Pathologist
    THIRD_PARTY.md
    src/
      source.rs                 # source identity, ranges, exclusions
      frontend/                 # adapter to reused preprocessing/parser/lookup
      facts/                    # rule-specific CST observations and local facts
      symbols/                  # reused symbol/type/overload lookup interface
      dependencies/             # typed dependency graph + queries
      models/                   # simple API/function model registry
      policy/                   # scoped conventions and explicit policy
      rules/{bug,errors,simplify,tests,design,architecture,review,security}/
      engine.rs
      diagnostic.rs
      config.rs
  slopjeger-cli/src/
    main.rs
    git.rs
    output/{text,json,sarif}.rs
tests/fixtures/
tests/integration/
docs/rules/
docs/adr/
benchmarks/
```

**Execution model.** Use a batch library with explicit phase boundaries. The CLI handles paths, Git, output and exit status. Core accepts read-only source snapshots and validated options, returns structured results and never launches a process. The frontend depends on source types. Rules consume immutable facts and produce observations. Only the reporting layer assigns final blocking status. Keep rule registration static.

```text
request -> validate settings -> compile enabled rules into one analysis plan
                                |
                     per snapshot (base first if requested)
                                |
          inventory -> raw syntax checks and/or semantic extraction
                                |
                owned file summaries in stable path order
                                |
           optional declaration index -> resolve uses -> local checks
                                |
             optional graph, clone groups, component cohorts
                                |
                    findings + coverage + evidence
                                |
           compare snapshots or baseline -> policy -> sorted report
```

| Boundary | Contract and invariants |
| --- | --- |
| Snapshot | One root-relative path namespace per scan side. List, read, probe, resolve includes and load ignore files through the same provider. Reject escapes and symlinks outside scope. Record content digests and detect changing inputs before reuse. A required inconsistent read fails the operation. |
| Analysis plan | Union enabled rule requirements, expand prerequisites once, reject missing producers or cycles in the stage graph. A source include cycle is data handled separately. Expose stage counters to tests. |
| Worker | Own parser, tree, scratch state and budget per task. Raw checks run before tree disposal. Semantic tasks carry translation unit, ordered include roots, defines, language settings and header entry state. Default to separate contexts whenever equivalence is unknown. |
| Summary | Emit owned declarations, unresolved use sites, guard/return observations, original spans, provenance and coverage as needed. Resolve pending uses after freezing the index. If a rule needs additional syntax, retain compact rule-specific observations during extraction. No project-wide tree retention. |
| Reduction | Merge by normalized path, context and byte position before assigning internal IDs. Use logical identities for comparisons across runs. Process snapshots sequentially and retain only the base evidence required for comparison. |
| Reporting | Retain raw findings and suppression records separately. Compare evidence before applying waivers. Emit one ordered report with related sites, coverage and gate decisions. Presentation changes cannot affect identity. |

Example plans for testing isolation

- `bug.branch-clone` needs only raw syntax and original spans.
- `errors.lossy-conversion` needs local guards, a resolved result contract and return evidence. Request preprocessing for context-dependent declarations. No graph or clone index is required.
- An include-only forbidden edge needs resolved includes and component membership. A direct-call policy additionally needs symbol resolution. Neither requires SCC analysis unless cycles are requested.
- `errors.strategy-drift` requires comparable base cohorts. Reject explicit selection without a base. Omit history rules from ordinary profile expansion.

Rust dependency candidates: `tree-sitter`, `tree-sitter-cpp` (prefer the versions already supported by the reused frontend), `clap`, `serde`, `serde_json`, `toml`, `ignore`, `globset`, `thiserror`, stable hashing, bounded parallelism if beneficial. Reuse graph/index infrastructure where useful; ordinary adjacency maps and a standard SCC implementation suffice if no reusable implementation exists. Do not add every suggested dependency preemptively. Pin a compatible version/revision, document MSRV, ensure the distribution needs no C++ compiler, build, SQLite or network at runtime. A build toolchain may be needed to compile the Rust/grammar dependencies.
