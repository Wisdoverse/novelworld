#!/usr/bin/env python3
"""Measure image-present startup on a disposable GitHub-hosted Linux runner."""

import argparse
from contextlib import closing
import hashlib
from http.client import HTTPConnection, HTTPException
import json
import os
from pathlib import Path
import platform
import secrets
import signal
import socket
import subprocess
import time

STARTS = 40
BLOCK_SIZE = 8
COMPOSE_WAIT_SECONDS = 180
DEADLINE_SECONDS = 195
PROBE_SECONDS = 1
APPS = ("user-service", "novel-service", "agent-service", "narrative-service", "gateway", "frontend")
HEALTHY = {"postgres", *APPS[:-1]}
RUNNING = {"frontend", "nginx"}
MIGRATOR = "postgres-migrate"
SERVICES = HEALTHY | RUNNING | {MIGRATOR}
PATHS = ("/live", "/health", "/ready", "/")
DOCKER = ["docker", "--context", "default"]


def run(argv, env, timeout=30):
    return subprocess.run(
        argv, env=env, text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        check=True, timeout=timeout,
    ).stdout


def compose(project, empty_env):
    return [*DOCKER, "compose", "--env-file", str(empty_env), "--project-name", project,
            "-f", "docker-compose.yml"]


def configuration(command, env, project):
    model = json.loads(run([*command, "config", "--format", "json"], env))
    active = {name: service for name, service in model["services"].items() if not service.get("profiles")}
    if active.keys() != SERVICES:
        raise ValueError("unexpected enabled service set")
    if any(not active[name].get("healthcheck") for name in HEALTHY):
        raise ValueError("missing required health checks")
    for section in ("volumes", "networks"):
        for name, settings in model.get(section, {}).items():
            if settings.get("external") or settings.get("name") != f"{project}_{name}":
                raise ValueError("unexpected resource ownership")
    for name, service in active.items():
        fixed_name = service.get("container_name")
        if fixed_name and fixed_name != f"{project}-{name}":
            raise ValueError("unexpected container name")
    return active


def resources(project, env):
    label = f"label=com.docker.compose.project={project}"
    return any([
        run([*DOCKER, "ps", "-aq", "--filter", label], env).strip(),
        run([*DOCKER, "network", "ls", "-q", "--filter", label], env).strip(),
        run([*DOCKER, "volume", "ls", "-q", "--filter", label], env).strip(),
    ])


def unique_port(used):
    # The runner is exclusive to this job. Bind-to-ephemeral checks the port
    # before passing it to Compose, which publishes only on loopback.
    for _ in range(50):
        with socket.socket() as reservation:
            reservation.bind(("127.0.0.1", 0))
            port = reservation.getsockname()[1]
        if port not in used:
            used.add(port)
            return port
    raise RuntimeError("no unused loopback port")


def full_probe(port, deadline):
    attempts = 0
    while time.monotonic() < deadline:
        attempts += 1
        try:
            for path in PATHS:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError
                with closing(HTTPConnection("127.0.0.1", port, timeout=min(remaining, 2))) as connection:
                    connection.request("GET", path)
                    if connection.getresponse().status != 200:
                        raise ValueError("unexpected public probe status")
            if time.monotonic() <= deadline:
                return attempts
        except (HTTPException, OSError, ValueError):
            time.sleep(max(0, min(PROBE_SECONDS, deadline - time.monotonic())))
    raise TimeoutError("public readiness deadline")


def event_trace(raw, started, finished):
    gates = {}
    observed = []
    for line in raw.splitlines():
        event = json.loads(line)
        attributes = event["Actor"]["Attributes"]
        name = attributes.get("com.docker.compose.service")
        action = event["Action"]
        timestamp = event["timeNano"]
        if name not in SERVICES or not started <= timestamp <= finished:
            continue
        if action in ("start", "die", "health_status: healthy", "health_status: unhealthy"):
            observed.append({"service": name, "action": action,
                             "engine_offset_ms": (timestamp - started) / 1e6})
        reached = ((name in HEALTHY and action == "health_status: healthy")
                   or (name in RUNNING and action == "start")
                   or (name == MIGRATOR and action == "die" and attributes.get("exitCode") == "0"))
        if reached:
            gates.setdefault(name, timestamp)
    if gates.keys() != SERVICES:
        raise ValueError("incomplete engine readiness trace")
    last = max(gates.values())
    return {
        "events": observed,
        "last_required_services": sorted(name for name, timestamp in gates.items() if timestamp == last),
        "last_required_engine_offset_ms": (last - started) / 1e6,
    }


def verify_containers(command, env, expected):
    ids = run([*command, "ps", "--all", "--quiet"], env).split()
    if len(ids) != len(SERVICES):
        raise ValueError("wrong number of containers")
    pattern = '{{ index .Config.Labels "com.docker.compose.service" }} {{.Image}} {{.State.Status}} {{.State.ExitCode}} {{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}} {{.RestartCount}}'
    lines = run([*DOCKER, "inspect", "--format", pattern, *ids], env).splitlines()
    seen = set()
    for line in lines:
        name, image, state, exit_code, health, restarts = line.split()
        if name in seen or name not in expected or image != expected[name]["id"] or restarts != "0":
            raise ValueError("invalid measured image or lifecycle")
        seen.add(name)
        if name == MIGRATOR:
            if state != "exited" or exit_code != "0":
                raise ValueError("migration container did not complete successfully")
        elif state != "running" or (name in HEALTHY and health != "healthy"):
            raise ValueError("required service lost readiness")
    if seen != SERVICES:
        raise ValueError("wrong service identities")


def sample(study_env, empty_env, project, port, expected, migrations, result):
    env = study_env | {"CONTAINER_PREFIX": project, "NGINX_HTTP_PORT": str(port)}
    command = compose(project, empty_env)
    if resources(project, env):
        raise ValueError("study project already owns resources")
    started_setup = time.monotonic()
    active = configuration(command, env, project)
    if any(active[name]["image"] != expected[name]["reference"] for name in SERVICES):
        raise ValueError("image references changed")
    result["setup_ms"] = (time.monotonic() - started_setup) * 1000

    up = [*command, "up", "--detach", "--no-build", "--pull", "never",
          "--wait", "--wait-timeout", str(COMPOSE_WAIT_SECONDS)]
    try:
        result["stage"] = "compose_wait"
        started_wall = time.time_ns()
        started = time.monotonic()
        run(up, env, DEADLINE_SECONDS)
        result["compose_wait_ms"] = (time.monotonic() - started) * 1000
        result["stage"] = "public_readiness"
        attempts = full_probe(port, started + DEADLINE_SECONDS)
        result["readiness_ms"] = (time.monotonic() - started) * 1000
        finished_wall = time.time_ns()
        result["probe_attempts"] = attempts

        result["stage"] = "validate_trace"
        verify_containers(command, env, expected)
        migration_id = run([*command, "ps", "--all", "--quiet", MIGRATOR], env).strip()
        logs = run([*DOCKER, "logs", migration_id], env)
        applied = [line.removeprefix("Applying /migrations/") for line in logs.splitlines()
                   if line.startswith("Applying /migrations/")]
        if applied != migrations:
            raise ValueError("migration list differs from checkout")
        raw = run([*DOCKER, "events", "--since", str(started_wall // 10**9),
                   "--until", str((finished_wall + 10**9 - 1) // 10**9),
                   "--filter", "type=container", "--filter", f"label=com.docker.compose.project={project}",
                   "--format", "{{json .}}"], env)
        result.update(event_trace(raw, started_wall, finished_wall))
        result["migration_count"] = len(applied)
        result.update(outcome="complete", stage="complete")
    except (TimeoutError, subprocess.TimeoutExpired):
        result["outcome"] = "timeout"
        result["failure_elapsed_ms"] = (time.monotonic() - started) * 1000
    except (subprocess.CalledProcessError, ValueError, KeyError) as error:
        result["outcome"] = "failed"
        result["failure_elapsed_ms"] = (time.monotonic() - started) * 1000
        result["error_type"] = type(error).__name__
        if isinstance(error, subprocess.CalledProcessError):
            result["exit_code"] = error.returncode
    finally:
        cleanup = time.monotonic()
        result["cleanup_ok"] = False
        run([*command, "down", "--volumes", "--timeout", "15"], env, 75)
        if resources(project, env):
            raise ValueError("study project cleanup left resources")
        result["cleanup_ok"] = True
        result["cleanup_ms"] = (time.monotonic() - cleanup) * 1000


def summarize(rows):
    seconds = sorted(row["readiness_ms"] for row in rows
                     if row.get("outcome") == "complete" and row.get("cleanup_ok"))
    count = len(seconds)
    return {
        "attempts": len(rows),
        "complete": count,
        "timeouts": sum(row.get("outcome") == "timeout" for row in rows),
        "failures": len(rows) - count - sum(row.get("outcome") == "timeout" for row in rows),
        "p95_ms": seconds[(95 * count + 99) // 100 - 1] if count else None,
        "min_ms": seconds[0] if count else None,
        "max_ms": seconds[-1] if count else None,
    }


def write_report(path, report):
    rows = report["samples"]
    summary = summarize(rows)
    report["summary"] = summary | {
        "cohort_complete": summary["complete"] == STARTS,
        "blocks": [summarize(rows[index:index + BLOCK_SIZE]) for index in range(0, len(rows), BLOCK_SIZE)],
    }
    pending = path.with_suffix(".tmp")
    pending.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    pending.replace(path)


def study(path, empty_env):
    if (os.environ.get("GITHUB_ACTIONS"), os.environ.get("RUNNER_ENVIRONMENT"), platform.system()) != (
        "true", "github-hosted", "Linux",
    ):
        raise RuntimeError("study requires a disposable GitHub-hosted Linux runner")
    cohort = f"nwstartup-{secrets.token_hex(6)}"
    env = {key: os.environ[key] for key in ("HOME", "PATH")}
    env |= dict(CACHE_MODE="postgres", REDIS_URL="memory://", RATE_LIMIT_RPS="1",
                LLM_API_KEY="", LLM_API_URL="http://127.0.0.1:9", LAYA_API_KEY="",
                S3_ENABLED="false", NGINX_HTTP_BIND="127.0.0.1")
    env.update({key: secrets.token_hex(32) for key in (
        "POSTGRES_PASSWORD", "JWT_SECRET", "RUNTIME_CONFIG_KEY", "INTERNAL_SERVICE_TOKEN",
    )})
    env.update({f"{name.upper().replace('-', '_')}_IMAGE": f"{cohort}-{name}:local" for name in APPS})
    migrations = sorted(file.name for file in Path("infra/postgres/migrations").glob("*.sql"))
    if not migrations:
        raise ValueError("missing migration bundle")
    report = {
        "schema_version": 1, "planned_starts": STARTS, "block_size": BLOCK_SIZE, "cohort": cohort,
        "compose_sha256": hashlib.sha256(Path("docker-compose.yml").read_bytes()).hexdigest(),
        "runner": {"label": "ubuntu-latest", "architecture": platform.machine(), "cpus": os.cpu_count(),
                   "memory_bytes": os.sysconf("SC_PHYS_PAGES") * os.sysconf("SC_PAGE_SIZE"),
                   "image": os.environ.get("ImageVersion")},
        "profile": "production-compose-smoke-minimum-postgres",
        "public_paths": PATHS, "public_probe_interval_seconds": PROBE_SECONDS,
        "compose_wait_timeout_seconds": COMPOSE_WAIT_SECONDS, "start_deadline_seconds": DEADLINE_SECONDS,
        "expected_migrations": migrations, "setup": {}, "samples": [],
    }
    prep = cohort + "-prepare"
    prep_env = env | {"CONTAINER_PREFIX": prep}
    command = compose(prep, empty_env)
    try:
        report["stage"] = "metadata"
        report["source_sha"] = run(["git", "rev-parse", "HEAD"], env).strip()
        report["compose_version"] = run([*DOCKER, "compose", "version", "--short"], env).strip()
        report["engine_version"] = run([*DOCKER, "version", "--format", "{{.Server.Version}}"], env).strip()
        report["stage"] = "configuration"
        active = configuration(command, prep_env, prep)
        report["topology"] = {name: {
            "depends_on": {dependency: spec.get("condition") for dependency, spec in service.get("depends_on", {}).items()},
            "health_interval": service.get("healthcheck", {}).get("interval"),
        } for name, service in active.items()}
        for operation, targets in (("pull", ("postgres", "nginx")), ("build", APPS)):
            report["stage"] = operation
            before = time.monotonic()
            run([*command, operation, *targets], prep_env, 3600)
            report["setup"][f"{operation}_seconds"] = time.monotonic() - before
        report["stage"] = "inspect_images"
        before = time.monotonic()
        images = {}
        for name, service in active.items():
            reference = service["image"]
            image, = json.loads(run([*DOCKER, "image", "inspect", reference], env))
            image_health = (image["Config"].get("Healthcheck") or {}).get("Test", [])
            # Services without a Compose healthcheck are traced at container
            # start only when their actual image has no healthcheck either.
            if name in RUNNING and image_health not in ([], ["NONE"]):
                raise ValueError("unexpected image-defined readiness gate")
            images[name] = {"reference": reference, "id": image["Id"], "repo_digests": image.get("RepoDigests") or []}
        report["images"] = images
        report["setup"]["inspect_seconds"] = time.monotonic() - before
        used = set()
        report["stage"] = "samples"
        for index in range(STARTS):
            project = f"{cohort}-{index:02}"
            port = unique_port(used)
            row = {"index": index, "block": index // BLOCK_SIZE, "project": project,
                   "loopback_port": port, "stage": "setup"}
            report["samples"].append(row)
            try:
                sample(env, empty_env, project, port, images, migrations, row)
            finally:
                write_report(path, report)
        report["stage"] = "complete"
    except (Exception, KeyboardInterrupt) as error:
        report["error_type"] = type(error).__name__
        if isinstance(error, subprocess.CalledProcessError):
            report["exit_code"] = error.returncode
        return 1
    finally:
        write_report(path, report)
    return 0 if report["summary"]["cohort_complete"] else 1


def self_test():
    rows = [{"outcome": "complete", "cleanup_ok": True, "readiness_ms": index}
            for index in range(1, STARTS + 1)]
    assert summarize(rows)["p95_ms"] == 38
    assert summarize(rows + [{"outcome": "timeout"}, {"outcome": "complete", "cleanup_ok": False}]) == {
        "attempts": 42, "complete": 40, "timeouts": 1, "failures": 1,
        "p95_ms": 38, "min_ms": 1, "max_ms": 40,
    }
    def event(service, action, timestamp):
        return json.dumps({"Action": action, "timeNano": timestamp, "Actor": {"Attributes": {
            "com.docker.compose.service": service, "exitCode": "0",
        }}})
    trace = [event(name, "health_status: healthy", 2) for name in HEALTHY - {"gateway"}]
    trace += [event(name, "start", 2) for name in RUNNING]
    trace += [event(MIGRATOR, "die", 2), event("gateway", "health_status: healthy", 3)]
    assert event_trace("\n".join(trace), 1, 4)["last_required_services"] == ["gateway"]
    try:
        event_trace("\n".join(trace[:-1]), 1, 4)
    except ValueError:
        pass
    else:
        raise AssertionError("incomplete readiness trace accepted")
    print("Image-present readiness summary and trace self-check passed.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", type=Path)
    parser.add_argument("--empty-env", type=Path)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not args.report or not args.empty_env or args.empty_env.read_bytes() != b"":
        parser.error("--report and --empty-env pointing to an empty file are required")

    def interrupt(_signum, _frame):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, interrupt)
    return study(args.report, args.empty_env)


if __name__ == "__main__":
    raise SystemExit(main())
