"""Validate checked-in JSON and SARIF reports against their schemas."""

import argparse
import hashlib
import json
from pathlib import Path

from jsonschema import Draft202012Validator, FormatChecker
from jsonschema.validators import validator_for

ROOT = Path(__file__).resolve().parents[1]
SCHEMA = ROOT / "docs/schemas/check-report-v1.schema.json"
GOLDENS = ROOT / "crates/slopjeger-cli/tests/fixtures/golden"
SARIF_SCHEMA_SHA256 = "c3b4bb2d6093897483348925aaa73af03b3e3f4bd4ca38cef26dcb4212a2682e"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sarif-schema", type=Path, help="local copy of the OASIS SARIF 2.1.0 Errata 01 schema")
    args = parser.parse_args()
    schema = json.loads(SCHEMA.read_text(encoding="utf-8"))
    Draft202012Validator.check_schema(schema)
    validator = Draft202012Validator(schema)
    for name in (
        "advisory", "blocking", "clean", "failure", "suppressed",
        "lossy-conversion", "lossy-conversion-unresolved", "local-rules",
        "project-graph", "project-clones", "project-conventions",
        "project-conventions-incomplete", "baseline-review", "project-history",
    ):
        report = GOLDENS / f"{name}.json"
        validator.validate(json.loads(report.read_text(encoding="utf-8")))
        print(f"{report.name}: valid")
    if args.sarif_schema is not None:
        raw = args.sarif_schema.read_bytes()
        if hashlib.sha256(raw).hexdigest() != SARIF_SCHEMA_SHA256:
            parser.error("SARIF schema does not match the pinned OASIS release")
        schema = json.loads(raw)
        validator_type = validator_for(schema)
        validator_type.check_schema(schema)
        sarif = validator_type(schema, format_checker=FormatChecker())
        for report in sorted(GOLDENS.glob("*.sarif")):
            sarif.validate(json.loads(report.read_text(encoding="utf-8")))
            print(f"{report.name}: valid")


if __name__ == "__main__":
    main()
