#!/usr/bin/env python3
"""Summarize bounded post-paragraph synthetic API observations."""
from collections import Counter
import hashlib
import json
from pathlib import Path
import sys


def request_signature(call):
    return json.dumps({key: call[key] for key in ("method", "path", "query", "body", "status", "outcome")
                       if key in call}, sort_keys=True)


raw = Path(sys.argv[1]).read_bytes()
rows = [json.loads(line) for line in raw.splitlines()]
failures = [r for r in rows if "error" in r]
print(json.dumps({"raw_sha256": hashlib.sha256(raw).hexdigest(), "expected": 42, "rows": len(rows),
                  "convergence_failures": [{k: row[k] for k in ("variant", "route", "block", "generated", "error")}
                                           for row in failures]}))
variants = ("baseline", "candidate")
routes = ("explicit", "neutral")
expected = []
for block in range(1, 11):
    arms, order = (variants, routes) if block % 2 else (variants[::-1], routes[::-1])
    expected.extend((arm, route, block, False) for arm in arms for route in order)
expected.extend((arm, "neutral", 0, True) for arm in variants)
schedule = [(r["variant"], r["route"], r["block"], r["generated"]) for r in rows]
for route in routes:
    counts = {}
    for variant in variants:
        group = [r for r in rows if r["route"] == route and r["variant"] == variant
                 and not r["generated"] and "error" not in r]
        assert all(r["firstLabel"] == r["finalLabel"] == "canonical"
                   and 1000 <= r["quietMs"] <= r["settledAfterParagraphMs"] <= 10000
                   and r["readback"] == r["persisted"] for r in group)
        hits = Counter()
        navigation_counts = Counter()
        for row in group:
            navigation = Counter(request_signature(call) for call in row["api"])
            hits.update(navigation)
            navigation_counts.update(navigation.keys())
        counts[variant] = hits
        print(json.dumps({"variant": variant, "route": route, "accepted": len(group),
                          "terminal_progress": group[0]["persisted"] if group else None,
                          "requests": [{**json.loads(key), "occurrences": hits[key],
                                        "navigations": navigation_counts[key]}
                                       for key in sorted(hits)]}))
    print(json.dumps({"route": route, "same_request_signatures": counts["baseline"].keys() == counts["candidate"].keys(),
                      "same_occurrence_counts": counts["baseline"] == counts["candidate"]}))
for row in rows:
    if row["generated"] and "error" not in row:
        assert row["firstLabel"] in ("canonical", "generated") and row["finalLabel"] == "generated"
        print(json.dumps({key: row[key] for key in ("variant", "firstLabel", "firstVisibleMs", "finalLabel", "finalVisibleCheckMs",
                                                    "paragraphTransitions", "settledAfterParagraphMs", "persisted")}))
if schedule != expected or failures:
    raise SystemExit("incomplete or nonconvergent settled-reader corpus")
