# SlopJeger FAQ

## Do I need to build my C++ project first?

Run SlopJeger directly on your source tree. A plain check runs offline without a compiler, build files, Git, or `compile_commands.json`. You need Rust and a C/C++ build toolchain to build SlopJeger itself. [Installation](README.md#install-from-source)

## How do I run only the checks I care about?

Run `slopjeger rules` to list the checks and `slopjeger explain <rule-id>` for details. Use `--only` to select the complete rule set for one run, or use `.slopjeger.toml` to keep the team's settings alongside the code. Some rules need extra information such as component boundaries, include paths, or an explicit Git base. [Configuration](docs/configuration.md)

```sh
slopjeger check . --only bug.branch-clone,bug.empty-catch
```

## What does `--diff HEAD` compare?

It compares the committed `HEAD` snapshot with the files currently on disk, including staged and unstaged edits and eligible untracked files. Use a locally available base commit or ref to review a branch. A change to a header or another source of evidence can introduce a finding in an untouched file. [Git comparison](docs/architecture/changes.md)

## What should I check if a run reports zero findings?

Check that the expected rules and source paths were selected. In JSON output, look at `active_config.rules`, `coverage.empty_scope`, and `coverage.issues`. Missing includes, unsupported preprocessor conditions, and file-size limits can leave code partially analyzed or skipped. Configure include paths or defines where appropriate. Use `--strict-coverage` to fail a run with partial or skipped eligible files. [Configuration](docs/configuration.md) · [Report coverage](docs/diagnostics.md#report-and-policy-contract)

## How do I handle an intentional exception or existing findings?

For a specific exception, add a standalone comment immediately above the line where the finding begins. Include the exact rule ID and a reason.

```cpp
// slopjeger-ignore-next-line[bug.branch-clone]: branches are extended independently
```

For existing findings across a project, record a baseline once the scan has complete coverage. Use the same selection and settings when applying it. The comparison report shows findings that are new, matched, or uncertain and tracks stale baseline entries. [Baseline details](docs/architecture/changes.md#compare-findings-and-record-a-baseline)

```sh
slopjeger check . --write-baseline slopjeger-baseline.json
slopjeger check . --baseline slopjeger-baseline.json
```

## Can I run it in CI or use the output with a coding agent?

Use `--format json` for structured review or `--format sarif` for code-scanning tools. Advisory findings can appear in a successful run with exit code `0`. Exit code `2` signals a failed check or strict coverage failure. Read the report for findings and coverage before deciding what needs review. [Diagnostics and exit codes](docs/diagnostics.md#profiles-and-exit-semantics)

## Does SlopJeger fix findings automatically?

SlopJeger points you to the affected code and provides evidence and suggestions. Review the surrounding code before making a change, particularly where a fix could affect control flow or an error contract.
