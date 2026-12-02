#!/usr/bin/env python3
"""Measure the synthetic capacity first turn with an observing Novel proxy."""

import argparse
import json
import os
from pathlib import Path
import uuid
import statistics
import sys
import time
from concurrent.futures import ThreadPoolExecutor

import run as capacity

BATCHES = 25
CONCURRENCY = 8


def reset(profile, *, observe=False, delay=0):
    capacity.expect(capacity.http_request(
        profile.provider_url, "POST", "/__control__/reset",
        payload={"delays_ms": {"world_turn": delay}, "world_timing": observe},
    ), 200, "reset synthetic world timing")


def create_worlds(profile, users):
    reset(profile)
    fixture_source = capacity.build_source(profile.policy["workload"]["source_bytes_min"])
    profile.fixtures = [dict(user) for user in users]
    for fixture in profile.fixtures:
        response = capacity.expect(profile.admit_fixture_upload(fixture, fixture_source),
                                   202, "upload synthetic world timing fixture")
        fixture["novel_id"] = response.json()["novel_id"]
        profile.wait_novel_ready(fixture)
    profile.prepare_worlds()
    return profile.fixtures


def observations(profile):
    return capacity.expect(capacity.http_request(
        profile.provider_url, "GET", "/__control__/world-timing",
    ), 200, "read synthetic world timing").json()["events"]


def measure_batch(profile, fixtures, index):
    reset(profile, observe=True)
    participants = [(slot, fixture, str(uuid.uuid4()),
                     profile.world_action(0, target_id=fixture["canon_event_id"]))
                    for slot, fixture in enumerate(fixtures)]
    results = capacity.barrier_batch(participants, lambda entry, released_at:
        (*entry, profile.submit_world_turn(entry[1], entry[2], entry[3], released_at)))
    traces = observations(profile)
    provider_calls = capacity.provider_stats(profile.provider_url)["calls"]
    profile.check("first_turn_provider_calls", provider_calls.get("world_turn") == CONCURRENCY)
    rows = []
    for slot, fixture, _, _, response in results:
        profile.check("first_turn_response", response.status == 200 and
                      response.json()["world_state"]["state"]["open_world"]["turn_number"] == 1,
                      batch=index, slot=slot, status=response.status)
        matching = [event for event in traces if event[1] == fixture["novel_id"]]
        provider = [event for event in matching if event[0] == "provider"]
        reads = sorted([event for event in matching if event[0] == "progress"], key=lambda event: event[2])
        profile.check("first_turn_trace", len(provider) == 1 and len(reads) == 7 and
                      all(event[4] == 200 for event in reads), batch=index, slot=slot,
                      provider_calls=len(provider), progress_reads=len(reads))
        _, _, provider_start, provider_end, _, source = provider[0]
        profile.check("first_turn_read_order", source == 2 and
                      reads[1][3] <= provider_start < reads[2][2],
                      batch=index, slot=slot, source_high_water=source)
        provider_seconds = (provider_end - provider_start) / 1e9
        reads_seconds = [(event[3] - event[2]) / 1e9 for event in reads]
        elapsed = response.elapsed - provider_seconds
        profile.check("positive_provider_excluded_time", elapsed > 0, batch=index, slot=slot)
        rows.append({
            "slot": slot, "source_high_water": source, "progress_reads": reads_seconds,
            "elapsed_seconds": response.elapsed, "provider_seconds": provider_seconds,
            "provider_excluded_seconds": elapsed,
            "optimistic_remove_one_proxy_read_seconds": elapsed - max(reads_seconds[2:4]),
        })
    turn_ids = capacity.sql_uuid_list(entry[2] for entry in results)
    novel_ids = capacity.sql_uuid_list(entry[1]["novel_id"] for entry in results)
    persisted = capacity.pg_scalar(
        "SELECT "
        f"(SELECT COUNT(*) FROM world_turns WHERE id IN ({turn_ids}) AND status = 'completed') || ':' || "
        f"(SELECT COUNT(*) FROM world_states WHERE novel_id IN ({novel_ids}) "
        "AND (state #>> '{open_world,turn_number}')::BIGINT = 1)"
    )
    profile.check("first_turn_durable", persisted == f"{CONCURRENCY}:{CONCURRENCY}", batch=index)
    if index == 0:
        reset(profile)
        for slot, fixture, turn, action, original in results:
            replay = profile.submit_world_turn(fixture, turn, action)
            conflict = profile.submit_world_turn(fixture, turn, dict(action, intent="conflicting synthetic action"))
            profile.check("exact_replay_and_conflict", replay.status == 200 and replay.body == original.body
                          and conflict.status == 409, slot=slot)
        profile.check("exact_replay_has_no_provider_calls",
                      capacity.provider_stats(profile.provider_url)["calls"].get("world_turn", 0) == 0)
    return rows


def check_late_rewind(profile, fixture):
    reset(profile, delay=5000)
    turn = str(uuid.uuid4())
    action = profile.world_action(0, target_id=fixture["canon_event_id"])
    with ThreadPoolExecutor(max_workers=1) as executor:
        pending = executor.submit(profile.submit_world_turn, fixture, turn, action)
        deadline = time.monotonic() + 10
        while capacity.provider_stats(profile.provider_url)["active"].get("world_turn", 0) != 1:
            if time.monotonic() >= deadline:
                raise capacity.ProfileError("synthetic generation did not enter the provider hold")
            time.sleep(0.05)
        capacity.expect(capacity.http_request(
            profile.api_url, "PUT", f"/progress/{fixture['novel_id']}", token=fixture["token"],
            payload={"current_chapter": 1},
        ), 204, "rewind held synthetic turn")
        profile.check("rewind_during_generation", capacity.provider_stats(
            profile.provider_url)["active"].get("world_turn", 0) == 1)
        result = pending.result()
    row = capacity.pg_scalar(
        "SELECT status || ':' || failure_code FROM world_turns WHERE id = '" + str(uuid.UUID(turn)) + "'"
    )
    advanced = capacity.pg_scalar(
        "SELECT (state #>> '{open_world,turn_number}')::BIGINT FROM world_states "
        f"WHERE novel_id = '{uuid.UUID(fixture['novel_id'])}'"
    )
    profile.check("late_rewind_fences_commit", result.status == 409 and
                  row == "failed:progress_rewind" and advanced == "0",
                  status=result.status)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--report", required=True)
    args = parser.parse_args()
    if os.environ.get("CACHE_MODE") != "redis":
        raise capacity.ProfileError("world timing requires the Redis capacity profile")
    policy = capacity.validate_policy(json.loads(Path("tools/capacity/policy-v1.json").read_text()))
    profile = capacity.CapacityProfile(policy, "http://127.0.0.1:18081/api",
                                       "http://127.0.0.1:18080", capacity.git_sha(None))
    profile.report["world_timing"] = {"batches": []}
    try:
        reset(profile)
        profile.setup_users()
        users = profile.fixtures[:CONCURRENCY]
        for index in range(-1, BATCHES):
            fixtures = create_worlds(profile, users)
            load = Path("/proc/loadavg").read_text().split()[0]
            pressure = Path("/proc/pressure/cpu").read_text().splitlines()[0].split()[1]
            rows = measure_batch(profile, fixtures, index)
            profile.report["world_timing"]["batches"].append(
                {"index": index, "load1": load, "cpu_some_avg10": pressure, "rows": rows})
            profile.write_report(args.report)
        measured = [batch for batch in profile.report["world_timing"]["batches"] if batch["index"] >= 0]
        rows = [row for batch in measured for row in batch["rows"]]
        summary = {}
        for key in ("elapsed_seconds", "provider_seconds", "provider_excluded_seconds",
                    "optimistic_remove_one_proxy_read_seconds"):
            samples = [row[key] for row in rows]
            summary[key] = {"p95": capacity.nearest_rank(samples),
                            "median": statistics.median(samples), "max": max(samples),
                            "batch_p95": [capacity.nearest_rank([row[key] for row in batch["rows"]])
                                          for batch in measured]}
        profile.report["world_timing"]["summary"] = summary
        check_late_rewind(profile, create_worlds(profile, users[:1])[0])
        profile.report["passed"] = True
        return 0
    except Exception as error:
        # Never publish response text or request paths from an unexpected failure.
        profile.report["error"] = type(error).__name__
        print("Synthetic world timing failed. See the report checks.", file=sys.stderr)
        return 1
    finally:
        profile.write_report(args.report)


if __name__ == "__main__":
    raise SystemExit(main())
