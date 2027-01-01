# Agent workflow and pilot

[Documentation](../README.md)

A short, practical AGENTS.md instruction (proposed after CLI exists):

> After changing C++ code, run `slopjeger check . --diff HEAD --format json`. Address genuine new findings while preserving project contracts and behavior. For a legitimate exception, explain why; do not manipulate tests, baselines or policy to obtain a clean result.

The tool provides machine-readable evidence and suggested next action. It does not call an agent itself. No plugin is required initially. Do not add automatic refactors or tests that merely satisfy the rule. Later consider a minimal safe fix subset only after manual review, exact byte/source hash guarding, conflict detection, dry-run, comment/encoding preservation, idempotence and optional explicitly requested compilation/test validation. Parse success alone is not semantic preservation. Never autofix error contracts, ownership, clone deletion or public signatures.

Proposed pilot protocol. Select at least two participating projects and 20 consecutive eligible changes per project. Begin in advisory mode. Record the revision pair, rule version, scan coverage, latency, reviewer disposition and resulting edit for each change, including clean scans. Keep data local unless sharing is authorized. Review after 40 changes or four weeks, whichever comes first. If the sample is incomplete, report that limitation and continue advisory operation. Require [precision and performance](benchmarks.md) and maintainer agreement before enabling any gate. Roll back a noisy rule to advisory immediately and retain its regression fixture.

Pilot measurements:
- genuine new findings per accepted patch and touched KLOC;
- rate of actionable vs legitimate/advisory/false positive findings;
- reviewer time and number of review iterations, CI integration effort and scan latency;
- tests pass rate and actual regression incidence; no increase in unnecessary churn;
- agent token/time overhead with/without linter;
- developer feedback on diagnostic clarity and actionable evidence.

Success means useful findings arrive early enough to be addressed and improve quality without materially disrupting development. Do not promise quantified savings before a pilot.

Record recurring mistakes with a minimized authorized example, the intended correction and a legitimate exception. Link duplicate observations to one candidate. The [follow-on plan](../plans/shared-rules-and-security.md) tracks how these candidates become shared checks and how security findings receive separate review.
