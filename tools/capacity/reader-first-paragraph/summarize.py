#!/usr/bin/env python3
"""Verify and summarize the registered cold reader fixture corpus."""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from math import ceil
from pathlib import Path
from statistics import median

def p95(values):
    order = sorted(values)
    return order[ceil(0.95 * len(order)) - 1]

def change(before, after):
    return 100 * (1 - after / before)

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("raw", type=Path)
    args = parser.parse_args()
    raw = args.raw.read_bytes()
    rows = [json.loads(line) for line in raw.splitlines()]
    failures = [row for row in rows if "error" in row]
    print(json.dumps({"raw_sha256": hashlib.sha256(raw).hexdigest(),
                      "rows": len(rows), "failures": len(failures),
                      "unstarted": sum(not row.get("attempted", True) for row in failures),
                      "failure_details": [
                          {k: row[k] for k in ("route", "block", "warmup", "error")}
                          for row in failures]}))
    assert len(rows) == 204, len(rows)
    assert Counter(row["route"] for row in rows if row["warmup"]) == {"explicit": 2, "neutral": 2}
    assert [row["route"] for row in rows[:4]] == ["explicit", "neutral", "explicit", "neutral"]
    measured = [row for row in rows if not row["warmup"]]
    groups = defaultdict(list)
    for row in measured:
        groups[row["route"]].append(row)
        if "error" in row:
            continue
        assert row["user"] == "user-1" and row["book"] == "novel-1"
        assert row["chapter"] == (3 if row["route"] == "explicit" else 2)
        if "chapterStart" in row:
            assert row["gateEnd"] <= row["chapterStart"] + 1 <= row["chapterEnd"] + 1 <= row["visible"] + 2
        if "optimisticVisible" in row:
            assert row["visible"] > row["moduleEnd"] >= row["moduleStart"] >= row["gateEnd"] - 1
            assert row["maxOverlap"] == min(
                row["gateEnd"] - row["gateStart"], row["moduleEnd"] - row["moduleStart"]
            )
            assert row["optimisticVisible"] == row["visible"] - row["maxOverlap"]
    for block in range(1, 11):
        first, second = ("explicit", "neutral") if block % 2 else ("neutral", "explicit")
        assert [row["route"] for row in measured if row["block"] == block] == [first] * 10 + [second] * 10
    all_complete = True
    for route, group in groups.items():
        assert len(group) == 100
        valid = [row for row in group if "error" not in row]
        complete = len(valid) == 100
        all_complete &= complete
        attributed = [row for row in valid if "optimisticVisible" in row]
        actual = [row["visible"] for row in valid]
        predicted = [row["optimisticVisible"] for row in attributed]
        modelled = [row for row in valid if "generousVisible" in row]
        generous = [row["generousVisible"] for row in modelled]
        mixed = [row.get("optimisticVisible", row["generousVisible"]) for row in modelled]
        modelled_actual = [row["visible"] for row in modelled]
        paired = []
        for block in range(1,11):
            pair = [row for row in modelled if row["block"] == block]
            if pair:
                paired.append(change(p95([row["visible"] for row in pair]),
                                     p95([row.get("optimisticVisible", row["generousVisible"]) for row in pair])))
        durations = {
            "setup_through_auth": [r["gateEnd"] - r["gateStart"] for r in modelled],
            "reader_asset_span": [r["moduleEnd"] - r["moduleStart"] for r in attributed],
            "max_overlap": [r["maxOverlap"] for r in attributed],
            "canonical_request": [r["chapterEnd"] - r["chapterStart"] for r in modelled],
            "auth_to_reader_data": [r["firstReaderData"] - r["gateEnd"] for r in modelled],
        }
        print(json.dumps({
            "route": route, "accepted": len(valid), "failed": len(group) - len(valid),
            "asset_attribution": len(attributed), "gate_attribution": len(modelled), "median_visible_ms": median(actual) if actual else None,
            "p95_visible_ms": p95(actual) if complete else None,
            "bytes_only_p95_ms": p95(predicted) if complete and len(predicted) == 100 else None,
            "bytes_only_p95_percent_same_rows": change(p95([r["visible"] for r in attributed]), p95(predicted)) if complete and len(predicted) == 100 else None,
            "mixed_p95_ms": p95(mixed) if complete and len(mixed) == 100 else None,
            "mixed_p95_percent": change(p95(modelled_actual), p95(mixed)) if actual else None,
            "generous_p95_ms": p95(generous) if complete and len(generous) == 100 else None,
            "generous_p95_percent": change(p95(modelled_actual), p95(generous)) if actual else None,
            "mixed_block_percent": {"median": median(paired), "min": min(paired), "max": max(paired)} if complete and len(paired) == 10 else None,
            "duration_ms": {key: {"median": median(values), "p95": p95(values)} for key, values in durations.items() if values},
        }))
    if not all_complete:
        raise SystemExit("incomplete authorized navigation corpus")

if __name__ == "__main__":
    main()
