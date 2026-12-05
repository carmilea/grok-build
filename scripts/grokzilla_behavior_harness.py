#!/usr/bin/env python3
"""Deterministic Grokzilla behavior fixtures; live provider runners are opt-in and not implemented."""

import argparse
import json
import os
from pathlib import Path

PAID_AUTHORIZATION_ENV = "GROKZILLA_PAID_RUN_AUTHORIZATION"
PAID_AUTHORIZATION_TOKEN = "I authorize this paid provider run"
FIXTURES = Path(__file__).with_name("grokzilla_behavior_fixtures.json")


def paid_run_authorized() -> bool:
    return os.environ.get(PAID_AUTHORIZATION_ENV) == PAID_AUTHORIZATION_TOKEN


def run_offline() -> dict:
    document = json.loads(FIXTURES.read_text(encoding="utf-8"))
    if document.get("version") != 1:
        raise ValueError("unsupported behavior fixture version")
    results = []
    totals = {
        "input_tokens": 0,
        "output_tokens": 0,
        "cache_read_tokens": 0,
        "cache_write_tokens": 0,
        "wall_time_ms": 0,
    }
    for task in document["tasks"]:
        paired = sorted(task["tool_calls"]) == sorted(task["tool_results"])
        replayed = task["replayed_reasoning"] == task["expected_reasoning"]
        passed = paired and replayed
        results.append({"id": task["id"], "behavior": task["behavior"], "passed": passed})
        for name in totals:
            totals[name] += task["usage"][name]
    return {
        "mode": "offline",
        "passed": sum(result["passed"] for result in results),
        "total": len(results),
        "pass_rate": sum(result["passed"] for result in results) / len(results),
        "metrics": totals,
        "results": results,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--paid-run",
        action="store_true",
        help="select the live provider runner (requires explicit environment authorization)",
    )
    args = parser.parse_args()
    if args.paid_run:
        if not paid_run_authorized():
            parser.error(
                f"paid runs require {PAID_AUTHORIZATION_ENV}={PAID_AUTHORIZATION_TOKEN!r}"
            )
        parser.error("paid provider runner is not implemented; no request was sent")
    print(json.dumps(run_offline(), indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
