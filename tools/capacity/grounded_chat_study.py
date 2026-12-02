#!/usr/bin/env python3
"""Measure the stock fixed-delay grounded Agent stream on fresh timelines."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import math
import os
from pathlib import Path
import sys

import run as capacity

BATCHES = 25
STREAMS = 8
HOLD_MS = 1000


def fresh_fixtures(profile, users, used_novels):
    capacity.provider_reset(profile.provider_url)
    source = capacity.build_source(profile.policy["workload"]["source_bytes_min"])
    profile.fixtures = [dict(user) for user in users]

    def upload(fixture):
        result = capacity.expect(profile.admit_fixture_upload(fixture, source), 202,
                                 "admit synthetic chat fixture")
        fixture["novel_id"] = result.json()["novel_id"]
        profile.wait_novel_ready(fixture)

    with ThreadPoolExecutor(max_workers=2) as executor:
        list(executor.map(upload, profile.fixtures))
    novels = {fixture["novel_id"] for fixture in profile.fixtures}
    profile.check("fresh_independent_novels",
                  len(novels) == STREAMS + 1 and novels.isdisjoint(used_novels),
                  count=len(novels))
    used_novels.update(novels)
    profile.prepare_worlds()


def eligible_times(samples, provider):
    successes = []
    overloads = 0
    for sample in samples:
        first = sample["first_content_seconds"]
        commit = sample["commit_ack_seconds"]
        if (sample["http_status"] == 200 and sample["transport_outcome"] == "eof"
                and sample["replayed"] is False
                and all(type(value) in (float, int) and math.isfinite(value)
                        for value in (first, commit))
                and 0 < first <= commit):
            successes.append(first)
        elif (sample["http_status"] == 503 and sample["transport_outcome"] == "http_error"
              and first is None and commit is None and sample["replayed"] is None):
            overloads += 1
    if (len(samples) != STREAMS + 1 or len(successes) != STREAMS or overloads != 1
            or provider["calls"].get("stream") != STREAMS
            or provider["peak"].get("stream") != STREAMS
            or provider["active"].get("stream") != 0
            or provider["delays_ms"].get("stream") != HOLD_MS):
        raise capacity.ProfileError("ineligible synthetic grounded-chat batch")
    return successes


def summarize(study):
    measured = [batch for batch in study["batches"] if batch["index"] >= 0 and batch["passed"]]
    seconds = [value for batch in measured for value in batch["first_content_seconds"]]
    hold_seconds = HOLD_MS / 1000
    sub_hold_samples = sum(value < hold_seconds for value in seconds)
    hold_observed = sub_hold_samples == 0 if seconds else None
    pooled_p95 = capacity.nearest_rank(seconds) if seconds else None
    return {
        "complete_batches": len(measured),
        "eligible_samples": len(seconds),
        "minimum_first_content_seconds": min(seconds) if seconds else None,
        "sub_hold_samples": sub_hold_samples,
        "hold_observed": hold_observed,
        "pooled_p95_seconds": pooled_p95,
        "batch_p95_seconds": [capacity.nearest_rank(batch["first_content_seconds"]) for batch in measured],
        "target_possible_at_pooled_p95": .75 * pooled_p95 >= hold_seconds if hold_observed else None,
    }


def self_test():
    sample = dict(http_status=200, transport_outcome="eof", replayed=False,
                  first_content_seconds=1.1, commit_ack_seconds=1.2)
    overload = dict(http_status=503, transport_outcome="http_error", replayed=None,
                    first_content_seconds=None, commit_ack_seconds=None)
    provider = dict(calls={"stream": 8}, peak={"stream": 8}, active={"stream": 0},
                    delays_ms={"stream": 1000})
    assert eligible_times([sample] * 8 + [overload], provider) == [1.1] * 8
    below_hold = eligible_times(
        [dict(sample, first_content_seconds=0.9)] + [sample] * 7 + [overload], provider,
    )
    assert below_hold == [0.9] + [1.1] * 7
    disproved = summarize({"batches": [
        {"index": 0, "passed": True, "first_content_seconds": below_hold},
    ]})
    assert disproved["eligible_samples"] == 8
    assert disproved["minimum_first_content_seconds"] == 0.9
    assert disproved["sub_hold_samples"] == 1
    assert disproved["hold_observed"] is False
    assert disproved["pooled_p95_seconds"] == 1.1
    assert disproved["target_possible_at_pooled_p95"] is None
    for broken in (dict(sample, replayed=True), dict(sample, first_content_seconds=None),
                   dict(sample, first_content_seconds=0), dict(sample, commit_ack_seconds=None)):
        try:
            eligible_times([sample] * 7 + [broken, overload], provider)
        except capacity.ProfileError:
            continue
        raise AssertionError("ineligible sample entered denominator")
    assert summarize({"batches": [
        {"index": -1, "passed": True, "first_content_seconds": [2] * 8},
        {"index": 0, "passed": True, "first_content_seconds": [1.1] * 8},
        {"index": 1, "passed": False},
    ]}) == {"complete_batches": 1, "eligible_samples": 8, "minimum_first_content_seconds": 1.1,
            "sub_hold_samples": 0, "hold_observed": True, "pooled_p95_seconds": 1.1,
            "batch_p95_seconds": [1.1], "target_possible_at_pooled_p95": False}
    print("Grounded chat eligibility and partial cohort self-check passed.")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--report")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not args.report:
        parser.error("--report is required")
    if os.environ.get("CACHE_MODE") != "redis" or not os.environ.get("REDIS_PASSWORD"):
        raise capacity.ProfileError("grounded-chat study requires the stock Redis capacity profile")
    policy = capacity.validate_policy(json.loads(Path("tools/capacity/policy-v1.json").read_text()))
    assert (policy["workload"]["stream_concurrency"], policy["workload"]["provider_delay_ms"]) == (STREAMS, HOLD_MS)
    profile = capacity.CapacityProfile(policy, "http://127.0.0.1:18081/api",
                                       "http://127.0.0.1:18080", capacity.git_sha(None))
    study = {"planned_batches": BATCHES, "batches": []}
    profile.report["grounded_chat_study"] = study
    try:
        profile.setup_users()
        users = profile.fixtures
        assert len({user["user_id"] for user in users}) == STREAMS + 1
        used_novels = set()
        for index in range(-1, BATCHES):
            profile.report["checks"] = []
            profile.report["phases"] = {}
            batch = {"index": index, "passed": False, "stage": "setup",
                     "checks": profile.report["checks"], "phases": profile.report["phases"]}
            study["batches"].append(batch)
            fresh_fixtures(profile, users, used_novels)
            batch["stage"] = "stream"
            batch["load1"] = Path("/proc/loadavg").read_text().split()[0]
            batch["cpu_some_avg10"] = Path("/proc/pressure/cpu").read_text().splitlines()[0].split()[1]
            profile.chat_saturation_phase()
            batch["first_content_seconds"] = eligible_times(
                batch["phases"]["stream_observations"]["samples"],
                batch["phases"]["stream"]["provider"],
            )
            batch.update(stage="complete", passed=True)
            profile.write_report(args.report)
        profile.report["passed"] = True
        return 0
    except Exception as error:
        profile.report["error"] = type(error).__name__
        print("Grounded-chat study stopped. See the sanitized partial report.", file=sys.stderr)
        return 1
    finally:
        study["summary"] = summarize(study)
        profile.report.pop("checks", None)
        profile.report.pop("phases", None)
        profile.write_report(args.report)


if __name__ == "__main__":
    raise SystemExit(main())
