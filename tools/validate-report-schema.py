"""Validate the checked-in check reports against the versioned JSON schema."""

import json
from pathlib import Path

from jsonschema import Draft202012Validator

ROOT = Path(__file__).resolve().parents[1]
SCHEMA = ROOT / "docs/schemas/check-report-v1.schema.json"
GOLDENS = ROOT / "crates/slopjeger-cli/tests/fixtures/golden"


def main():
    schema = json.loads(SCHEMA.read_text(encoding="utf-8"))
    Draft202012Validator.check_schema(schema)
    validator = Draft202012Validator(schema)
    for name in (
        "advisory", "blocking", "clean", "failure", "suppressed",
        "lossy-conversion", "lossy-conversion-unresolved", "local-rules",
        "project-graph", "project-clones", "project-conventions",
        "project-conventions-incomplete", "baseline-review",
    ):
        report = GOLDENS / f"{name}.json"
        validator.validate(json.loads(report.read_text(encoding="utf-8")))
        print(f"{report.name}: valid")


if __name__ == "__main__":
    main()
