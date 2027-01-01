# Changelog

## 0.1.0

First advisory pilot release of SlopJeger, a source-only C++ linter. [Installation](README.md#install-from-source) · [Release validation](docs/validation/M4.md)

### Checks

- Five default syntax checks cover identical branches, empty catch handlers, chained comparisons, redundant trailing returns, and trivially passing GoogleTest assertions. [Syntax checks](docs/rules/syntax-preview.md)
- Five opt-in error-handling checks review lost typed errors, failure paths that return success, mixed error channels, discarded results, and marked stubs. [Error-handling checks](docs/rules/error-checks.md) · [Marked stubs](docs/rules/placeholder-success.md)
- Three opt-in project checks review forbidden component dependencies, duplicate function bodies, and differences in error conventions. [Architecture checks](docs/rules/graph-checks.md) · [Duplicate bodies](docs/rules/clones.md) · [Error conventions](docs/rules/error-checks.md)
- Five opt-in Git review checks flag new component cycles, new helpers that duplicate an existing body, drift from prior error conventions, weakened GoogleTest assertions, and new or retargeted inline suppressions. [Git review](docs/architecture/changes.md#project-history-findings)

### Review and reporting

- Scan a whole project or selected paths. Configure rules, exclusions, include paths, and supported error contracts in `.slopjeger.toml`. Record an intentional exception with a reasoned next-line suppression. [Configuration](docs/configuration.md)
- Compare worktree findings with a local Git revision or record a baseline for existing findings. Reports track uncertain matches, suppression activity, and coverage gaps. [Comparison and baselines](docs/architecture/changes.md#compare-findings-and-record-a-baseline)
- Read findings in the terminal or export versioned JSON and SARIF 2.1.0 for automation. Reports include original source locations and identify partial or skipped inputs. [Reports and exit codes](docs/diagnostics.md)
