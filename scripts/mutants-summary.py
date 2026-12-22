#!/usr/bin/env python3
"""Add up the shards of one cargo-mutants sweep.

    scripts/mutants-summary.py <dir> <shards>

<dir> holds one folder per shard, `mutants-report-<n>` from 0, each a
`mutants.out`. The last line printed has the shape of cargo-mutants' own summary
and counts every shard; its duration is that of the slowest one. When a shard
did not run to its end there is no such line: a partial count reads like a
result and is not one. It then names those shards and exits 1.
"""

import json
import sys
from datetime import datetime
from pathlib import Path

# As cargo-mutants names them: the word in its summary, the key in outcomes.json.
COUNTS = [
    ("missed", "missed"),
    ("caught", "caught"),
    ("unviable", "unviable"),
    ("timeouts", "timeout"),
]


def unfinished(report):
    """Why this shard has no result, or None when it has one."""
    if not (report / "outcomes.json").is_file():
        return "left no report"
    lab = json.loads((report / "outcomes.json").read_text())
    for outcome in lab["outcomes"]:
        if outcome["scenario"] == "Baseline" and outcome["summary"] != "Success":
            return "failed its tests without a mutant"
    planned = len(json.loads((report / "mutants.json").read_text()))
    if lab["end_time"] is None or lab["total_mutants"] != planned:
        return f"stopped after {lab['total_mutants']} of {planned} mutants"
    return None


def minutes(lab):
    # To the second: the tool writes nanoseconds, which fromisoformat may refuse.
    start, end = (
        datetime.fromisoformat(lab[key][:19]) for key in ("start_time", "end_time")
    )
    return round((end - start).total_seconds() / 60)


def survivors(reports):
    for word, name in (("MISSED", "missed.txt"), ("TIMEOUT", "timeout.txt")):
        for report in reports:
            for line in (report / name).read_text().splitlines():
                yield f"{word} {line}"


def main():
    root, shards = Path(sys.argv[1]), int(sys.argv[2])
    reports = [root / f"mutants-report-{n}" for n in range(shards)]
    reasons = [(n, unfinished(report)) for n, report in enumerate(reports)]
    cut = [f"shard {n} {reason}" for n, reason in reasons if reason]
    if cut:
        print(
            f"NOT A RESULT: {len(cut)} of {shards} shards did not finish: "
            + "; ".join(cut)
        )
        sys.exit(1)

    labs = [json.loads((report / "outcomes.json").read_text()) for report in reports]
    for line in survivors(reports):
        print(line)
    total = sum(lab["total_mutants"] for lab in labs)
    counts = ", ".join(f"{sum(lab[key] for lab in labs)} {word}" for word, key in COUNTS)
    slowest = max(minutes(lab) for lab in labs)
    print(f"{total} mutants tested in {slowest}m on {shards} shards: {counts}")


if __name__ == "__main__":
    main()
