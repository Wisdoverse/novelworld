#!/usr/bin/env python3
"""Compare the registered PostgreSQL import writers on one isolated Linux runner."""

import argparse
import hashlib
import io
import json
import math
import os
from pathlib import Path
import re
import shutil
import signal
import statistics
import subprocess
import tarfile
import tempfile
import time

BEFORE = "1329d1bc7799e71d56acbbf13180010474d4b77b"
AFTER = "9af5219448d20ee382c609421cdde64db6cd6850"
HARNESS = Path("services/novel-service/tests/import_write_measurement.rs")
HARNESS_SHA256 = "5923a1bee5c558f530dc42d24b8069b9e4cfaf60397d6d6364c69c0be696a239"
IMAGE = "pgvector/pgvector:pg18@sha256:2ba9ca5f2e7daa0f0e7723cba1ee9167bab54efd3640516a44ac1a928dd67e7a"
ROUNDS, WARMUPS, SAMPLES = 10, 2, 20
CALLERS = ("acceptance", "replacement")
RECORD = re.compile(
    r"^rev=(before|after) block=(\d+) caller=(acceptance|replacement) "
    r"phase=(warmup|measured) index=(\d+) elapsed_ms=([\d.]+) status=(ok|fenced|error) "
    r"(load1=.*)$", re.M
)


def run(command, *, timeout=60, cwd=None, env=None, data=None, check=True, deadline=True):
    if deadline:
        timeout = min(timeout, DEADLINE - time.monotonic())
        if timeout <= 0:
            raise TimeoutError("experiment deadline expired")
    process = subprocess.Popen(command, cwd=cwd, env=env, start_new_session=True,
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                               stdin=subprocess.PIPE if data is not None else subprocess.DEVNULL)
    try:
        output = process.communicate(data, timeout=timeout)[0]
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        output = process.communicate()[0]
        if check:
            raise RuntimeError(f"{command[0]} exceeded its deadline")
        return 124, output
    if check and process.returncode:
        # Command output can contain environment details or connection strings.
        raise RuntimeError(f"{command[0]} returned {process.returncode}")
    return process.returncode, output


def output(command, **kwargs):
    return run(command, **kwargs)[1]


def digest(data):
    return hashlib.sha256(data).hexdigest()


def common_harness(raw):
    assert digest(raw) == HARNESS_SHA256
    text = raw.decode()
    original = """        ensure!(
            counts.writer_calls() <= MAX_WRITER_STATEMENTS,
            "{caller} writer DML exceeds {MAX_WRITER_STATEMENTS} statements"
        );"""
    replacement = """        if std::env::var("NW768_CONTROL").as_deref() == Ok("before") {
            ensure!(
                (counts.chapter_calls, counts.chunk_delete_calls, counts.chunk_calls)
                    == (400, 400, 4_001),
                "{caller} did not execute all 4,801 per-row writer operations"
            );
        } else {
            ensure!(
                counts.writer_calls() <= MAX_WRITER_STATEMENTS,
                "{caller} writer DML exceeds {MAX_WRITER_STATEMENTS} statements"
            );
        }"""
    assert text.count(original) == 1
    text = text.replace(original, replacement)
    assert text.count('format!("error:{error:#}")') == 2
    text = text.replace('format!("error:{error:#}")', '"error".to_owned()').replace(
        "Err(error) => {\n                failures += 1;", "Err(_) => {\n                failures += 1;")
    assert text.count("    let raw = source();") == 2
    return text.replace("    let raw = source();", """    let raw = source();
    ensure!(raw.len() == 4_191_643, "unexpected registered fixture bytes");""").encode()


def pressure(path):
    return {line.split()[0]: {kv.split("=")[0]: float(kv.split("=")[1])
                             for kv in line.split()[1:]}
            for line in Path(path).read_text().splitlines()}


def cgroup_for(pid):
    raw = Path(f"/proc/{pid}/cgroup").read_text().splitlines()
    relative = next((line[3:].lstrip("/") for line in raw if line.startswith("0::")), None)
    if relative is None:
        raise ValueError("unified cgroup is unavailable")
    return Path("/sys/fs/cgroup") / relative


def cgroup_state(path):
    return {"cpu_pressure": pressure(path / "cpu.pressure"),
            "io_pressure": pressure(path / "io.pressure"),
            "cpu_stat": (path / "cpu.stat").read_text(),
            "io_stat": (path / "io.stat").read_text()}


def host_state(cgroup, database_group, root):
    cpu = list(map(int, Path("/proc/stat").read_text().splitlines()[0].split()[1:9]))
    return {"monotonic": time.monotonic(), "cpu": cpu,
            "cpu_pressure": pressure("/proc/pressure/cpu"),
            "io_pressure": pressure("/proc/pressure/io"),
            "runner_cgroup": cgroup_state(cgroup),
            "postgres_cgroup": cgroup_state(database_group),
            "disk_free_bytes": shutil.disk_usage(root).free,
            "load": os.getloadavg()}


def allocation(cgroup):
    cpus = len(os.sched_getaffinity(0))
    limits = []
    for path in [cgroup, *cgroup.parents]:
        if not path.is_relative_to("/sys/fs/cgroup"):
            break
        qfile = path / "cpu.max"
        if qfile.exists():
            quota, period = qfile.read_text().split()
            limits.append([quota, int(period)])
            if quota != "max":
                cpus = min(cpus, int(quota) / int(period))
    return cpus, limits


def interval(a, b):
    delta = [y - x for x, y in zip(a["cpu"], b["cpu"], strict=True)]
    assert len(delta) == 8 and min(delta) >= 0 and sum(delta) > 0
    elapsed = b["monotonic"] - a["monotonic"]
    stalled = (b["io_pressure"]["full"]["total"] - a["io_pressure"]["full"]["total"]) / 1e6
    assert elapsed > 0 and stalled >= 0
    return {"elapsed_seconds": elapsed, "idle": delta[3] / sum(delta),
            "steal": delta[7] / sum(delta), "full_io": stalled / elapsed}


def quiet(stats, cpus):
    return (cpus > 0 and stats["elapsed_seconds"] >= 120 and stats["idle"] >= .90
            and stats["steal"] <= .01 and stats["full_io"] <= .01)


def eligible(block, arm, pair):
    rows = block["samples"]
    actual = {(r["arm"], r["pair"], r["caller"], r["phase"], r["index"]) for r in rows}
    expected = {(arm, pair, caller, "warmup" if index < WARMUPS else "measured", index)
                for caller in CALLERS for index in range(WARMUPS + SAMPLES)}
    return (block["exit"] == 0 and len(rows) == len(expected) and actual == expected
            and all(r["status"] == "ok" for r in rows))


def samples(log):
    return [dict(arm=arm, pair=int(pair), caller=caller, phase=phase, index=int(index),
                 ms=float(ms), status=status, pressure=host)
            for arm, pair, caller, phase, index, ms, status, host in RECORD.findall(log)]


def p95(values):
    return sorted(values)[math.ceil(.95 * len(values)) - 1] if values else None


def summary(blocks):
    result = {}
    for caller in CALLERS:
        selected = {arm: [r["ms"] for b in blocks for r in b["samples"]
                          if r["arm"] == arm and r["caller"] == caller
                          and r["phase"] == "measured" and r["status"] == "ok"]
                    for arm in ("before", "after")}
        values = {arm: p95(v) for arm, v in selected.items()}
        paired = {}
        for block in blocks:
            arm, pair = block["arm"], block["pair"]
            if eligible(block, arm, pair):
                paired.setdefault(pair, {})[arm] = p95([
                    r["ms"] for r in block["samples"] if r["caller"] == caller
                    and r["phase"] == "measured"])
        ratios = [v["after"] / v["before"] for v in paired.values()
                  if v.get("before") and "after" in v]
        result[caller] = {"samples": {a: len(v) for a, v in selected.items()}, "p95_ms": values,
                          "ratio": values["after"] / values["before"]
                          if values["before"] and values["after"] is not None else None,
                          "paired_ratios": ratios,
                          "median_paired_ratio": statistics.median(ratios) if ratios else None}
    return result


def active_pressure_problem(stats):
    if stats is None:
        return "timed_block_pressure_readings_missing"
    # The writer and PostgreSQL can generate I/O stalls during their own work.
    # Guest steal instead measures time the hypervisor withheld from the guest.
    if stats["steal"] > .01:
        return "timed_block_guest_steal_threshold_failed"
    return None


def score_cohort(report, save, measure, end_wal):
    quiet_state = report["quiet"]
    if not quiet_state["passed"]:
        report["stop_reason"] = ("quiet_preflight_readings_missing"
                                 if quiet_state["interval"] is None or quiet_state["effective_cpus"] is None
                                 else "quiet_preflight_threshold_failed")
        save()
        return
    for pair in range(ROUNDS):
        for arm in (("before", "after") if pair % 2 == 0 else ("after", "before")):
            block = measure(arm, pair)
            block["eligible"] = eligible(block, arm, pair)
            report["blocks"].append(block)
            save()
            try:
                block["wal_end"] = end_wal()
            except (OSError, RuntimeError):
                block["wal_end"] = None
            if not block["eligible"]:
                report["stop_reason"] = "timed_block_ineligible"
            elif block["wal_end"] is None:
                report["stop_reason"] = "timed_block_wal_unavailable"
            elif problem := active_pressure_problem(block["interval"]):
                report["stop_reason"] = problem
            save()
            print(f"pair={pair} arm={arm} exit={block['exit']} samples={len(block['samples'])}", flush=True)
            if "stop_reason" in report:
                return


def self_test():
    assert p95(list(range(1, 201))) == 190
    edge = dict(elapsed_seconds=120, idle=.9, steal=.01, full_io=.01)
    assert quiet(edge, 1)
    for weak in (dict(idle=.8999), dict(steal=.01001), dict(full_io=.01001), dict(elapsed_seconds=119)):
        assert not quiet(edge | weak, 1)
    assert not quiet(edge, 0)
    log = "\n".join(f"rev=before block=0 caller={caller} "
                    f"phase={'warmup' if i < 2 else 'measured'} index={i} "
                    "elapsed_ms=1.500 status=ok load1=0"
                    for i in range(22) for caller in CALLERS)
    block = {"samples": samples(log), "exit": 0}
    assert eligible(block, "before", 0)
    assert not eligible(block | {"exit": 124}, "before", 0)
    assert not eligible({"samples": block["samples"][:-1], "exit": 0}, "before", 0)
    failed = {"samples": samples(log.replace("status=ok", "status=fenced", 1)), "exit": 0}
    assert not eligible(failed, "before", 0)
    visits = []
    writes = []
    def measure(arm, pair):
        visits.append((arm, pair))
        return {"arm": arm, "pair": pair, "exit": failed["exit"], "samples": failed["samples"]}

    def end_wal():
        visits.append("wal")
        return "0/123"

    for observed in (None, edge | {"idle": .89}):
        report = {"quiet": {"passed": False, "interval": observed, "effective_cpus": 1}, "blocks": []}
        score_cohort(report, lambda: writes.append(json.dumps(report)), measure, end_wal)
        assert not visits and report["stop_reason"].startswith("quiet_preflight")
        assert json.loads(writes[-1])["blocks"] == []

    report = {"quiet": {"passed": True}, "blocks": []}
    score_cohort(report, lambda: writes.append(json.dumps(report)), measure, end_wal)
    assert visits == [("before", 0), "wal"]
    assert report["stop_reason"] == "timed_block_ineligible"
    assert json.loads(writes[-2])["blocks"][0]["samples"] == failed["samples"]
    assert json.loads(writes[-1])["blocks"][0]["wal_end"] == "0/123"
    visits.clear()
    high_io = edge | {"full_io": .25, "steal": 0}
    assert not quiet(high_io, 1)
    assert active_pressure_problem(high_io) is None
    assert active_pressure_problem(None) == "timed_block_pressure_readings_missing"

    def measure_active(arm, pair):
        visits.append((arm, pair))
        interval = high_io if arm == "before" else high_io | {"steal": .01001}
        return {"arm": arm, "pair": pair, "exit": 0, "interval": interval,
                "samples": [row | {"arm": arm, "pair": pair} for row in block["samples"]]}

    report = {"quiet": {"passed": True}, "blocks": []}
    score_cohort(report, lambda: writes.append(json.dumps(report)), measure_active, end_wal)
    assert visits == [("before", 0), "wal", ("after", 0), "wal"]
    assert report["stop_reason"] == "timed_block_guest_steal_threshold_failed"
    assert report["blocks"][0]["interval"]["full_io"] == .25
    envs = [build_environment(Path(arm), {"CARGO_TARGET_DIR": "shared", "RUSTC_WRAPPER": "cache"})
            for arm in (BEFORE, AFTER)]
    for key in ("CARGO_TARGET_DIR", "CARGO_BUILD_BUILD_DIR"):
        assert envs[0][key] != envs[1][key]
    assert all(not env["RUSTC_WRAPPER"] for env in envs)
    try:
        require_distinct_binaries({"before": digest(b"same"), "after": digest(b"same")})
    except RuntimeError as error:
        assert "identical measurement binaries" in str(error)
    else:
        raise AssertionError("identical binaries entered the comparison")
    require_distinct_binaries({"before": digest(b"one"), "after": digest(b"two")})
    raw = output(["git", "show", f"{AFTER}:{HARNESS}"])
    adapted = common_harness(raw).decode()
    assert "(400, 400, 4_001)" in adapted and "<= MAX_WRITER_STATEMENTS" in adapted
    assert "format!(\"error:" not in adapted
    print("Quiet gate, call controls, quantile and block eligibility self-check passed.")


def materialize(root, sha):
    directory = root / sha
    directory.mkdir()
    archive = output(["git", "archive", sha], timeout=180)
    with tarfile.open(fileobj=io.BytesIO(archive)) as source:
        source.extractall(directory, filter="data")
    return directory


def build_environment(tree, env):
    target = tree / "target"
    return env | {
        "CARGO_TARGET_DIR": str(target),
        "CARGO_BUILD_BUILD_DIR": str(target / "build-dir"),
        "RUSTC_WRAPPER": "",
        "RUSTC_WORKSPACE_WRAPPER": "",
    }


def require_distinct_binaries(hashes):
    if hashes["before"] == hashes["after"]:
        raise RuntimeError("registered writers produced identical measurement binaries")


def build(root, tree, env):
    env = build_environment(tree, env)
    target = Path(env["CARGO_TARGET_DIR"])
    target.mkdir()
    messages = output(
        ["cargo", "test", "--locked", "-p", "novel-service", "--test",
         "import_write_measurement", "--no-run", "--message-format=json"],
        cwd=tree, env=env, timeout=3600,
    )
    binaries = []
    for line in messages.splitlines():
        if line.startswith(b"{"):
            entry = json.loads(line)
            if (entry.get("reason") == "compiler-artifact" and entry.get("executable")
                    and entry["target"]["name"] == "import_write_measurement"):
                binaries.append(Path(entry["executable"]))
    assert len(binaries) == 1
    binary = root / f"writer-{tree.name}"
    assert binaries[0].resolve().is_relative_to(target)
    shutil.copyfile(binaries[0], binary)
    binary.chmod(0o700)
    # The copied executable is outside the exclusively owned build tree.
    shutil.rmtree(target)
    return binary


def psql(container, sql):
    return output(["docker", "exec", "-i", container, "psql", "-XAt",
                   "-U", "postgres", "-d", "novelworld_test", "-v", "ON_ERROR_STOP=1"],
                  data=sql).decode().strip()


def benchmark(report, save):
    with tempfile.TemporaryDirectory(prefix="nw-import-latency-") as work:
        root = Path(work)
        trees = {arm: materialize(root, sha) for arm, sha in (("before", BEFORE), ("after", AFTER))}
        before, after = trees.values()
        for name in ("Cargo.toml", "Cargo.lock"):
            assert (before / name).read_bytes() == (after / name).read_bytes()
        manifest = lambda tree: {p.relative_to(tree).as_posix(): digest(p.read_bytes())
                                 for p in (tree / "infra/postgres").rglob("*.sql")}
        assert manifest(before) == manifest(after)
        original = (after / HARNESS).read_bytes()
        amended = common_harness(original)
        report["identity"] = {
            "before": BEFORE, "after": AFTER, "original_harness_sha256": digest(original),
            "common_harness_sha256": digest(amended),
            "manifest_sha256": digest((after / "Cargo.toml").read_bytes()),
            "lock_sha256": digest((after / "Cargo.lock").read_bytes()),
            "postgres_sql": manifest(after), "image": IMAGE,
            "toolchain": output(["rustc", "-Vv"]).decode().strip(),
            "cargo": output(["cargo", "-V"]).decode().strip(),
            "profile": "test, debug=0, incremental=0, separate fresh targets",
            "source_tree": {arm: output(["git", "rev-parse", f"{tree.name}^{{tree}}"]).decode().strip()
                            for arm, tree in trees.items()},
            "writer_sha256": {
                arm: {name: digest((tree / "services/novel-service/src/infrastructure/persistence" / name).read_bytes())
                      for name in ("chapter_pg_repo.rs", "novel_pg_repo.rs")}
                for arm, tree in trees.items()
            },
        }
        env = os.environ | {"CARGO_PROFILE_DEV_DEBUG": "0",
                            "CARGO_PROFILE_TEST_DEBUG": "0", "CARGO_INCREMENTAL": "0"}
        binaries = {}
        for arm, tree in trees.items():
            (tree / HARNESS).write_bytes(amended)
            assert digest((tree / HARNESS).read_bytes()) == digest(amended)
            binaries[arm] = build(root, tree, env)
        hashes = {arm: digest(binary.read_bytes()) for arm, binary in binaries.items()}
        report["identity"]["binary_sha256"] = hashes
        save()
        require_distinct_binaries(hashes)
        output(["docker", "pull", IMAGE], timeout=300)
        container = output([
            "docker", "run", "--rm", "-d", "-p", "127.0.0.1::5432",
            "-e", "POSTGRES_HOST_AUTH_METHOD=trust", "-e", "POSTGRES_DB=novelworld_test",
            "-v", f"{after}/infra/postgres/init.sql:/docker-entrypoint-initdb.d/01_init.sql:ro",
            IMAGE, "-c", "shared_preload_libraries=pg_stat_statements",
        ], timeout=120).decode().strip()
        assert re.fullmatch(r"[a-f0-9]{64}", container)
        try:
            for _ in range(60):
                if not run(["docker", "exec", container, "sh", "-ec",
                            'test "$(cat /proc/1/comm)" = postgres && pg_isready -U postgres -d novelworld_test'],
                           timeout=5, check=False)[0]:
                    break
                time.sleep(1)
            else:
                raise RuntimeError("owned PostgreSQL was not ready")
            for migration in sorted((after / "infra/postgres/migrations").glob("*.sql")):
                psql(container, migration.read_bytes())
            settings = psql(container, b"SHOW server_version; SHOW fsync; SHOW synchronous_commit; "
                           b"SHOW shared_preload_libraries; SHOW full_page_writes;").splitlines()
            assert settings[0].startswith("18.") and settings[1:] == ["on", "on", "pg_stat_statements", "on"]
            report["postgres_settings"] = settings
            address = output(["docker", "port", container, "5432/tcp"]).decode().strip()
            assert re.fullmatch(r"127\.0\.0\.1:[0-9]+", address)
            env["TEST_DATABASE_URL"] = f"postgres://postgres@{address}/novelworld_test"
            controls = report["controls"] = {}
            for arm, binary in binaries.items():
                status, raw = run([str(binary), "count_import_write_statements", "--ignored", "--exact",
                                   "--nocapture"], env=env | {"NW768_CONTROL": arm}, timeout=180, check=False)
                counts = re.findall(r"^caller=(acceptance|replacement) writer_dml_calls=(\d+) "
                                    r"repository_calls=(\d+) committed_chapters=400 committed_chunks=4001$",
                                    raw.decode(errors="replace"), re.M)
                controls[arm] = {"exit": status, "counts": counts}
                assert status == 0 and {row[0] for row in counts} == set(CALLERS)
                assert [int(row[1]) for row in counts] == ([4801, 4801] if arm == "before" else [13, 13])
            # Negative control: the candidate gate must reject the old writer.
            status, rejection = run([str(binaries["before"]), "count_import_write_statements", "--ignored",
                                     "--exact", "--nocapture"], env=env | {"NW768_CONTROL": "after"},
                                    timeout=180, check=False)
            controls["candidate_cap_negative"] = {"exit": status, "cap_rejected":
                b"acceptance writer DML exceeds 48 statements" in rejection}
            assert status == 101 and controls["candidate_cap_negative"]["cap_rejected"]

            pid = output(["docker", "inspect", "--format", "{{.State.Pid}}", container]).decode().strip()
            try:
                group, database_group = cgroup_for("self"), cgroup_for(int(pid))
            except (OSError, ValueError):
                group = database_group = None

            def observed_host():
                try:
                    return host_state(group, database_group, root) if group and database_group else None
                except (OSError, ValueError, IndexError, KeyError):
                    return None

            def observed_interval(start, end):
                try:
                    return interval(start, end) if start and end else None
                except (AssertionError, KeyError, ValueError):
                    return None

            try:
                cpus, limits = allocation(group) if group else (None, [])
            except (OSError, ValueError, ZeroDivisionError):
                cpus, limits = None, []
            start = observed_host()
            time.sleep(120)
            end = observed_host()
            observed = observed_interval(start, end)
            report["quiet"] = {"start": start, "end": end, "interval": observed,
                               "effective_cpus": cpus, "quota_limits": limits,
                               "passed": bool(observed and cpus and quiet(observed, cpus))}
            save()
            def measure(arm, pair):
                wal_start = psql(container, b"SELECT pg_current_wal_lsn();")
                start = observed_host()
                wall = time.monotonic()
                status, raw = run([str(binaries[arm]), "time_import_writes", "--ignored",
                                   "--exact", "--nocapture"], timeout=720, check=False,
                                  env=env | {"NW728_REVISION": arm, "NW728_BLOCK": str(pair),
                                             "NW728_WARMUP": str(WARMUPS), "NW728_SAMPLES": str(SAMPLES)})
                block_seconds = time.monotonic() - wall
                end = observed_host()
                return {"arm": arm, "pair": pair, "exit": status, "wall_seconds": block_seconds,
                         "wal_start": wal_start, "host_start": start,
                         "host_end": end, "interval": observed_interval(start, end),
                         "samples": samples(raw.decode(errors="replace"))}

            score_cohort(report, save, measure,
                         lambda: psql(container, b"SELECT pg_current_wal_lsn();"))
        finally:
            status, _ = run(["docker", "stop", "-t", "5", container], timeout=20, check=False,
                            deadline=False)
            report["cleanup_exit"] = status


DEADLINE = math.inf


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not args.report or os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        parser.error("this experiment requires --report on a dedicated GitHub-hosted runner")
    global DEADLINE
    DEADLINE = time.monotonic() + 310 * 60
    report = {"schema": "import-write-latency-v1", "blocks": [], "verdict": "inconclusive"}
    def save():
        args.report.write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")

    started = time.monotonic()
    try:
        benchmark(report, save)
    except Exception as error:
        report["error"] = type(error).__name__
        print("Comparison could not complete. Inspect the sanitized report.", flush=True)
        return 1
    finally:
        report["wall_seconds"] = time.monotonic() - started
        report["summary"] = summary(report["blocks"])
        report["interference"] = any(
            active_pressure_problem(b["interval"]) is not None for b in report["blocks"]
        )
        if (len(report["blocks"]) == 2 * ROUNDS and all(b["eligible"] for b in report["blocks"])
                and report.get("quiet", {}).get("passed") and not report["interference"]
                and report.get("cleanup_exit") == 0 and "error" not in report
                and "stop_reason" not in report):
            report["verdict"] = ("met" if all(r["ratio"] <= .20 for r in report["summary"].values())
                                 else "missed")
        save()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
