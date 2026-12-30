# Configuring and extending shared rules

[Shared rule delivery](shared-rules-and-security.md#m5--shared-rules) · [Current configuration](../configuration.md) · [Rule interface](../architecture/rule-api.md)

Teams need to change a rule's activation, scope and parameters without editing the shared pack. Authors need to turn a recurring mistake into a check, even when no existing rule has the right configuration knob. The current CLI uses the compiled Rust catalog and supports the built-in `minimal`, `default` and `strict` profiles. M5 adds versioned configuration and typed rule declarations. Use the same reviewed cases to decide whether a language or Python authoring API earns a place alongside them.

## Configuration and rule selection

### Structure and compatibility

- Keep `.slopjeger.toml` as the entry point. Accept unversioned files valid under the current [configuration reference](../configuration.md) with their current defaults and validation. Add a version for new config features and version the pack manifest and matcher formats independently. Document compatibility, migration and rollback before releasing a breaking format. Unknown keys, unsupported versions, missing active rule parameters and invalid values produce a structured error with the config file and field. Validate supplied values even when their rule is disabled.
- Allow a root config to load an ordered list of explicitly named local TOML fragments. Merge fragments in declaration order and apply the root file last. Keep imports one level deep in the first release. Resolve config fragment paths under the selected policy root and rule source globs under the analyzed source root. Use the existing normalized root-relative glob syntax on Linux and Windows. Reject unreadable fragments, duplicate imports, paths outside the policy root and symlinks in policy inputs.
- Define merge behavior by field. Replace scalars and lists, including empty lists used to clear inherited values. Merge named rules, packs and profiles by ID, with later layers taking precedence per declared field. Within each rule's typed `parameters` table, replace a supplied parameter as a whole. Preserve list order where it has meaning, such as include search. This keeps an inherited exclusion or allowlist visible when a later file replaces it.
- A rule declares typed parameters with defaults, ranges and validation rules. Built-ins and pack rules use the same parameter mechanism where applicable. Add shared types such as path lists, bounded integers and exact function signatures only when rules need them. Reserve namespaced sections for registered extensions with their own schemas and versions. Validate each such section against the selected provider's schema. Keep existing core sections strict so misspellings remain visible.

### Effective policy and precedence

| Order | Source | Effect |
| --- | --- | --- |
| 1 | Engine and rule defaults | Apply built-in defaults and parameters declared by pack rules. Register rules from explicitly pinned packs. Shared rules start disabled unless selected by policy or an explicit local invocation. |
| 2 | Selected profile | Use a built-in profile or a named team profile that extends one built-in profile. A team profile adds and removes rule IDs. Select a single profile for a run. |
| 3 | Project and path policy | Apply global per-rule settings from the merged config, then matching path overrides for that rule. A rule declares which parameters can vary by path. Allow per-path enablement, severity and blocking where applicable. Key path overrides by the original primary finding path and preserve include context from the same snapshot. Reject conflicting values for the same field on an eligible path during planning, before running rule producers. |
| 4 | Local invocation | Preserve `--only` as an allowlist of rule IDs for the entire run. An ID in the list has its global selection set to enabled, including a rule disabled globally in config, and still observes explicit path overrides. Rules outside the list stay disabled in every path. `--enable` changes global selection for the specified IDs and preserves path overrides. `--disable` turns off the specified IDs in every path. Reject mixing these flags with `--only` or enabling and disabling one ID in the same invocation. |
| Final eligibility | Pack status, source scope and rule eligibility | A disabled pack gates all its rules. Explicit CLI selection of a rule from a disabled pack returns an actionable configuration error. Positional paths and analyzer source exclusions bound the eligible primary sites. A severity or blocking override stays subject to the rule's eligibility, observed evidence and the active threshold. |

Path policy can enable a rule for specific paths even when the profile leaves it off globally. Treat it as active for planning only where the effective rule scope intersects the selected input. Apply global scan exclusions before rule-specific scope. Distinguish a disabled rule from an active rule with missing evidence, a suppressed finding and a finding affected by a baseline. Disabled rules contribute zero findings and request zero stages unique to them. Shared prerequisites can still run for another enabled rule.

Provide a read-only inspection command, provisionally `slopjeger config explain --rule <id> --path <file>`, with text and JSON output. Show effective enablement, rule and pack versions, applicable profile and scope, configured parameters, advisory or blocking eligibility and the originating file or CLI option for each setting. `rules` and `explain` can describe registered disabled rules. A config validation command checks inputs and reports applicable settings without scanning for findings.

### Example team policy

This is proposed syntax for an M5 acceptance fixture. The imported team config pins the `acme` pack and supplies the organization defaults. The project extends the existing `default` profile, enables one pack rule, sets project-specific parameters and defines one exception.

```toml
version = 1
extends = ["policy/team.toml"]

[lint]
profile = "team-review"

[profiles.team-review]
base = "default"
enable = ["acme.header-spelling"]

[rules."acme.header-spelling"]
blocking = false

[rules."acme.header-spelling".parameters]
source_paths = ["src/**"]
header_paths = ["include/acme/api.hpp"]
allowed_spellings = ["<acme/api.hpp>"]

[[rules."acme.header-spelling".overrides]]
paths = ["src/legacy_adapter.cpp"]
enabled = false
reason = "Approved adapter for the legacy interface"
```

Set `enabled = false` and `overrides = []` on a rule to turn it off in project policy and clear inherited path overrides. Keep explicit path overrides when some components still need the rule. Set `enabled = false` on the registered pack to disable all its rules. A path exemption in checked-in policy carries a reason that is visible in effective settings and policy review. A one-site exception uses the existing reasoned inline suppression.

### Protected policy and report compatibility

In protected CI, the trusted job selects the analyzer version, invocation, pins, scope, exclusions (including `.slopjegerignore`) and any permitted baseline. Freeze those inputs for both source snapshots. Analyze the candidate's source and evaluate its policy edits in a separate validation and audit step. Report invalid candidate policy and keep enforcement on the approved settings. Changes to fragments, pack selection, profile, parameters, scope or severity become policy deltas. Any change in the classification of a source finding requires source evidence under the same effective policy. Losing scope or disabling a rule cannot establish that an issue was fixed.

Compare raw observations before applying waivers. In protected CI, carry forward a reasoned inline waiver from the trusted base only for an unambiguously matched finding with a corresponding current directive. Audit new or widened waivers as proposed policy changes. They take effect for gating after approval, through the policy input used by the trusted job. Preserve normal inline suppression behavior for local scans. A PR can remove an approved waiver and expose the finding again.

Canonicalize effective settings and keep file-and-field provenance available for inspection. Formatting or an equivalent configuration assembled from different fragments leaves the effective settings digest stable. Preserve the order of lists where it affects behavior. Parameter, scope and pack-version changes affect compatibility for baseline use. Version new report fields and preserve the existing report contract for projects that use the current config format. Diagnostics and provenance use relative paths and must omit sensitive data supplied through project policy.

## Rule authoring and extension

| Need | First option | Evidence required to expand support |
| --- | --- | --- |
| Adopt an existing rule with local paths, signatures or exceptions | Configure the installed rule using typed parameters and scoped policy | A second project pins the same rule ID and version with different valid parameters. |
| Author a rule over an existing supported fact | Declare a typed TOML matcher and test it in a shared pack | The same matcher covers a second reviewed use case with its own positive, legitimate negative and unsupported fixture. |
| Combine existing facts with reusable predicates | Prototype a small DSL with named bindings and explicit evidence sites | At least two independently reviewed rules need composition. Each uses facts the engine already supplies, and the prototype reduces author or reviewer effort compared with adding another one-off matcher. |
| Generate many related rules from structured team policy | Prototype a Python builder and validator API that exports the same static pack | A real catalog is easier to maintain through the builder, and pinned tooling regenerates equivalent pack bytes and reports in clean environments. |
| Observe a new C++ property | Add a narrow typed fact or native Rust rule with explicit analysis requirements | A minimized fixture shows the missing evidence. Review available frontend support, budget, confidence and whether other checks can reuse the fact. |

Use the existing rule ID for local parameter and policy changes. When a team extends a check with a distinct condition or evidence contract, publish the variant under its own namespaced ID and version. The first format supports reuse through matcher kinds and parameter schemas. A DSL can add named predicates local to a pack if the prototype earns them. Review intentional overlap when enabling a base rule and a variant together, and exercise their distinct IDs in selection, suppression and baseline fixtures.

### Reusable matcher design

Build one matcher around an observable C++ construct and expose the fields needed by multiple rules. Separate candidate selection from the property a rule requires. For example, a resolved include supplies the includer path, resolved target, written header name and delimiter. Rules can select paths and require either an allowed spelling or a particular delimiter for a header group. Rule declarations carry the actual values, diagnostic text and scope. Projects can change those values without rebuilding.

When the next pattern arrives, check whether it can be described through existing selectors and predicates. If a useful condition is missing, add the smallest typed predicate that applies to more than one reviewed rule. If the condition needs a new C++ fact, expose that fact with its source evidence and analysis requirements. A future resolved-call matcher, for example, could select by exact callee signature and distinguish supported uses of the result. API names and decisions about which outcomes are required belong in rule definitions or models.

Validate reuse with two distinct policies over the same facts, each with its own violation, nearest valid case and unsupported case. Include a same-name or same-spelling lookalike that resolves to a different entity. Preserve scope, overload identity and unknown results when making matchers more reusable. Keep predicates bounded and demand-driven. Compare the second declaration with the first to confirm it needs only pack data and no new Rust logic. Track missing predicates and missing C++ facts separately when measuring authoring coverage.

### Add a local rule and share it

The following file layout, TOML keys and validation command are proposed for M5. The current CLI uses the compiled Rust catalog. Its configuration can select existing rules. [Current contributor workflow](../../CONTRIBUTING.md)

1. Create a pack directory, for example `policy/packs/acme/`, with a manifest, rule declaration and fixture index. Give the rule a stable ID in a namespace your team owns. Select the supported construct and declare what the rule requires. Here the rule selects resolved includes by the includer and header paths and requires an allowed spelling.

   `pack.toml`

   ```toml
   format_version = 1
   id = "acme"
   release = "0.1.0"
   rules = ["rules/header-spelling.toml"]
   fixtures = "fixtures/cases.toml"
   ```

   `rules/header-spelling.toml`

   ```toml
   id = "acme.header-spelling"
   version = 1
   owner = "acme/cpp-maintainers"
   category = "architecture"
   title = "Use the public include spelling"
   rationale = "Keep public includes independent of the source file's directory."
   message = "This header was included using a noncanonical spelling."
   suggestion = "Use the configured spelling and verify that it resolves to the same header."
   matcher = "resolved-include"

   [parameters]
   source_paths = { type = "path-glob-list", required = true }
   header_paths = { type = "path-glob-list", required = true }
   allowed_spellings = { type = "string-list", required = true }

   [select]
   includer_globs = "source_paths"
   target_globs = "header_paths"

   [require]
   spelling_in = "allowed_spellings"
   ```

2. Add cases in `fixtures/cases.toml` with a source root, project parameters and expected observations. For this rule, test `#include "../include/acme/api.hpp"` and `#include <acme/api.hpp>` in the same `src/worker.cpp`, with `include` configured as an include directory. Both spellings resolve to `include/acme/api.hpp`. Expect a finding on the relative spelling and a clean result for the public spelling. Add an approved adapter case and a case where the header is missing. The missing header records incomplete evidence. Run the proposed `slopjeger rules validate policy/packs/acme` to replay the cases and print the pack's content digest on success. This authoring step works before the pack has been registered in a consuming project.
3. Register the pack in `.slopjeger.toml` or in a team config fragment. Point to the validated local copy and use its version and the digest printed by validation.

   ```toml
   [packs.acme]
   path = "policy/packs/acme"
   release = "0.1.0"
   digest = "<digest printed by validation>"
   enabled = true
   ```

   Add the rule parameters from the [example team policy](#example-team-policy), and make `include` available through `[frontend].include_paths` for this example. Run `slopjeger check . --only acme.header-spelling --format json` to review just this rule. Add the ID to a profile or set `enabled = true` in per-rule policy to run it by default. Registering a pack makes its rules available for selection.
4. Submit the rule, fixture replay and proposed version for review if others will use it. Publish the validated bytes as a versioned release. Another project can pin that release and supply its own paths and allowed spellings. Local development can use the same validation and pin workflow without publishing the rule.

The reuse fixture adds a separate rule with the same `resolved-include` matcher. It selects a group of vendor headers and uses a delimiter predicate to require angle brackets regardless of the exact written name. The two rule IDs, policies and messages are independent. Both use the same include resolution and evidence pipeline.

### Bounded DSL prototype

Pick fixture-backed cases that need composition and compare them with the first typed include matcher. One candidate is an exact modeled call whose result is discarded in a standalone statement in a selected scope. Start with the smallest composition the reviewed cases require. Candidate operations include binding a supported typed fact, testing structured fields or paths, combining predicates, and identifying primary and related evidence. Require statically known phase dependencies and typed bindings. A negative predicate needs a known fact or explicit complete scope for the tested relation. Missing, unresolved or unsupported evidence propagates as unknown. Bind evidence to original source ranges and keep macro spelling and invocation distinct.

Compile the prototype into the same typed rule plan used by TOML matchers. Keep evaluation read-only and deterministic with bounded nesting, candidate enumeration and emitted diagnostics. Establish limits with stress fixtures. Expose budget exhaustion as scoped coverage. Reject unknown predicates and incompatible fact phases before scanning. Start with predicates on a bounded candidate and add cross-fact queries only when a reviewed case and a measured execution bound justify them. Freeze a DSL grammar and publish a compatibility promise only if the prototype passes the authoring and execution criteria.

### Python authoring API prototype

Evaluate a Python API for constructing rules, parameterized templates, fixture manifests and pack releases. Its output is versioned data that can be reviewed, checked in, validated and pinned in the same way as a hand-authored pack. Export deterministic data through a small builder that targets the same schema and rule plan. Add parity fixtures for generated and hand-authored packs. Run Python explicitly during authoring or packaging. Offline `check` reads the compiled or exported pack through the existing Rust engine.

Keep executable callbacks outside the M5 runtime contract. Revisit a runtime extension only if real cases require behavior beyond a typed predicate, a data generator or a narrow native fact. A separate design would need to specify trusted installation, process isolation and resource limits, versioned inputs and outputs, failure handling, report parity and an execution model that preserves standalone offline scanning. Record the evidence and disposition of that option in the M5 validation report.

### Acceptance and release decisions

1. Verify a current unversioned config and JSON golden, a team preset with project replacements and an explicitly cleared list. Cover overlapping path overrides, invalid setting types, undeclared parameters, missing fragments, inactive and enabled packs, and C++ path matching on Linux and Windows. Confirm that registering a pack leaves the `default` selection unchanged until policy or the invocation selects a pack rule.
2. Exercise profile defaults, whole-rule and whole-pack disablement, path activation and deactivation, `--only`, additive CLI overrides and rejected combinations. Show why a rule is inactive. Assert no findings and no unique analysis stages when it is disabled. Exercise a scoped policy that still requires an included header as context. Show that products of the same matcher can be enabled, suppressed and versioned independently under their distinct IDs.
3. Replay the same source snapshots under trusted policy while a candidate patch disables a rule, adds a path exception, changes a fragment, edits `.slopjegerignore` or adds an inline waiver. Assert policy audit events, unchanged enforcement, baseline compatibility errors where applicable and stable report ordering across worker counts. Replay an approved waiver attached to an unchanged finding and a copied waiver beside a newly introduced finding. Test rollback to the prior config and pinned pack.
4. Implement both example include policies through the same matcher. Replay their fixtures without modifying the engine between rule declarations. Verify that the pack's category is discoverable independently of the team's namespace and whether the rule is enabled. Record which other reviewed patterns fit the existing fields and predicates, which require a new predicate and which need a new C++ fact.
5. Compare authoring the same reviewed checks as TOML declarations, with any DSL prototype and with any Python prototype that generates packs. Record applicability, fixture effort, time and reviewer feedback, execution cost and precise source and coverage parity. Run the accepted static pack on a clean host without Python. Keep the typed declaration format as the required M5 deliverable. Record whether to ship, revise or defer each optional authoring interface in `docs/validation/M5.md`.
