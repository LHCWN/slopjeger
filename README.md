# SlopJeger

A source-only C++ linter for reviewing code and Git changes. It reports findings with the source locations and evidence you need to review them. Plain scans run offline without a compiler, Git, or a compilation database. All 18 rules in the `0.1.0` pilot are advisory.

SlopJeger draws inspiration from Pathologist (Trace), a static analyzer for exploring C and C++ call graphs and tracking how values flow between functions. [Explore Pathologist](https://github.com/Last-Humans-Coding-Under-White-Nights/pathologist)

[Install a Linux or Windows pilot archive](docs/install.md)

## Install from source

Install from the SlopJeger checkout with Rust 1.95.0 or later and a C/C++ build toolchain.

```sh
cargo install --path crates/slopjeger-cli --locked
slopjeger --version
```

## Try it on a sample

Run this from the SlopJeger checkout to check a file with identical `if` and `else` branches.

```sh
slopjeger check --root crates/slopjeger-cli/tests/fixtures/branch-clone . --only bug.branch-clone
```

The first line of the report points to the `if` statement. The full report also points to both branch bodies.

```text
main.cpp:2:5: The explicit if and else bodies have identical syntax. [bug.branch-clone]
```

## Check a project

Run from your C++ project root. Use a file or directory path to narrow which locations can receive findings. Use `--only` to replace the enabled rule set for one run.

```sh
slopjeger check .
slopjeger check src --only bug.branch-clone,bug.empty-catch
slopjeger check . --only errors.lossy-conversion --format json
slopjeger explain errors.lossy-conversion
```

To share settings with your team, put `.slopjeger.toml` in the project root. This example keeps the default checks, adds `errors.lossy-conversion`, and sets a header search path. [Configuration guide](docs/configuration.md)

```toml
[scan]
exclude = ["build/**", "vendor/**"]

[frontend]
include_paths = ["include"]

[rules."errors.lossy-conversion"]
enabled = true
```

Text reports summarize how many files were fully analyzed, partial, or skipped. JSON and SARIF include coverage details by file. Completed checks with advisory findings or ordinary coverage limitations return exit code `0`. [Reports and exit codes](docs/diagnostics.md)

## Review a change

Use `--diff HEAD` to compare your worktree with the checked-out commit. For a branch review, supply a local base ref such as `origin/main`. The report shows introduced findings and uncertain matches. The second command selects two review rules and saves a SARIF report for CI. [Git comparison](docs/architecture/changes.md)

```sh
slopjeger check . --diff HEAD --format json
slopjeger check . --diff origin/main \
  --only tests.assertion-regression,review.new-suppression \
  --format sarif > slopjeger.sarif
```

## Track existing findings

Write a baseline from a complete scan, then apply it on later runs with the same settings and paths. The comparison report tracks matched, new, uncertain, and stale entries. [Baseline details](docs/architecture/changes.md#compare-findings-and-record-a-baseline)

```sh
slopjeger check . --write-baseline slopjeger-baseline.json
slopjeger check . --baseline slopjeger-baseline.json --format json
```

## Rules by group

**Default** rules run with `slopjeger check .` in a project without local rule settings. Enable **opt-in** rules with `--only` or in `.slopjeger.toml`. **Git diff** rules are opt-in and require `--diff`. Use `slopjeger rules` to list the installed rules. [Rule documentation](docs/rules/catalog.md)

### Correctness and simplification

| Rule | Runs in | What it flags |
| --- | --- | --- |
| `bug.branch-clone` | Default | Explicit `if` and `else` branches with identical bodies. |
| `bug.chained-comparison` | Default | Chained relational comparisons such as `low < value < high`. |
| `bug.empty-catch` | Default | Empty `catch` handlers with no documented reason. |
| `simplify.redundant-return` | Default | A bare `return;` at the end of an explicitly `void` function. |

### Error handling

| Rule | Runs in | What it flags |
| --- | --- | --- |
| `errors.failure-as-success` | Opt-in | A supported failure path that returns success. |
| `errors.ignored-result` | Opt-in | A known fallible or `[[nodiscard]]` result that is discarded or overwritten before use. |
| `errors.lossy-conversion` | Opt-in | A typed error converted to absence or a generic status. |
| `errors.mixed-domain-channels` | Opt-in | A function that reports domain failures through both an escaping exception and an error return. |
| `errors.placeholder-success` | Opt-in | An explicitly marked stub that always reports success. |
| `errors.inconsistent-strategy` | Opt-in | A result contract that differs from its configured peers. |
| `errors.strategy-drift` | Git diff | A new or changed result contract that differs from the convention in the base revision. |

### Architecture and duplication

| Rule | Runs in | What it flags |
| --- | --- | --- |
| `architecture.forbidden-dependency` | Opt-in | A dependency that violates a configured component boundary. |
| `architecture.new-component-cycle` | Git diff | A dependency that forms a new cycle between configured components. |
| `design.duplicate-body` | Opt-in | Function bodies with verified structural matches. |
| `design.duplicate-new-helper` | Git diff | A new helper with a matching implementation in the base revision. |

The cycle, new-helper, and error-strategy drift checks need a project-wide scan. Component checks need configured component paths. Error convention checks need configured groups of comparable operations. [Project configuration](docs/configuration.md#project-checks)

### Tests and review

| Rule | Runs in | What it flags |
| --- | --- | --- |
| `tests.trivial-assertion` | Default | A supported GoogleTest assertion that passes on a constant condition. |
| `tests.assertion-regression` | Git diff | A matched GoogleTest with a supported assertion replaced by literal `true` or its direct assertions removed. |
| `review.new-suppression` | Git diff | An added or retargeted next-line suppression. |

[FAQ](FAQ.md) · [Changelog](CHANGELOG.md) · [CLI workflows](docs/workflows.md) · [Documentation](docs/README.md) · [Contributing](CONTRIBUTING.md)
