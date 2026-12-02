#!/usr/bin/env python3
"""Measure image-present startup on a disposable GitHub-hosted Linux runner."""

import argparse
from contextlib import closing
from copy import deepcopy
from datetime import datetime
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
from tempfile import TemporaryDirectory
import time

STARTS = 40
BASELINE = "8528ca70a181999ab1eea5517547c8f6568b1c58"
ARMS = ("control", "candidate")
GRACE_SERVICES = {"narrative-service", "agent-service", "gateway"}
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


def compose(project, empty_env, compose_file="docker-compose.yml"):
    return [*DOCKER, "compose", "--env-file", str(empty_env), "--project-name", project,
            "--project-directory", str(Path.cwd()), "-f", str(compose_file)]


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
    return model, active


def verify_config_delta(control, candidate):
    normalized = deepcopy(candidate)
    for name in GRACE_SERVICES:
        before = control["services"][name]["healthcheck"]
        after = normalized["services"][name]["healthcheck"]
        if "start_period" in before or after.pop("start_period", None) != "15s":
            raise ValueError("unexpected readiness start period")
        if (before["interval"], before["timeout"], before["retries"]) != ("15s", "5s", 3):
            raise ValueError("unexpected readiness probe policy")
        if "start_interval" in before:
            raise ValueError("unexpected explicit start interval")
    if normalized != control:
        raise ValueError("unexpected effective Compose delta")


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
            statuses = {}
            for path in PATHS:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError
                with closing(HTTPConnection("127.0.0.1", port, timeout=min(remaining, 2))) as connection:
                    connection.request("GET", path)
                    statuses[path] = connection.getresponse().status
                    if statuses[path] != 200:
                        raise ValueError("unexpected public probe status")
            if time.monotonic() <= deadline:
                return attempts, statuses
        except (HTTPException, OSError, ValueError):
            time.sleep(max(0, min(PROBE_SECONDS, deadline - time.monotonic())))
    raise TimeoutError("public readiness deadline")


def event_trace(raw, started, finished, topology=None):
    gates = {}
    starts = {}
    observed = []
    for line in raw.splitlines():
        event = json.loads(line)
        attributes = event["Actor"]["Attributes"]
        name = attributes.get("com.docker.compose.service")
        action = event["Action"]
        timestamp = event["timeNano"]
        if name not in SERVICES or not started <= timestamp <= finished:
            continue
        if action == "start":
            starts.setdefault(name, timestamp)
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
    edges = []
    for child, service in (topology or {}).items():
        for parent, settings in service.get("depends_on", {}).items():
            condition = settings["condition"]
            time_by_service = starts if condition == "service_started" else gates
            if condition not in ("service_started", "service_healthy", "service_completed_successfully"):
                raise ValueError("unexpected dependency condition")
            parent_gate, child_start = time_by_service[parent], starts[child]
            if child_start < parent_gate:
                raise ValueError("dependent started before its required gate")
            edges.append({"parent": parent, "child": child, "condition": condition,
                          "parent_offset_ms": (parent_gate - started) / 1e6,
                          "child_offset_ms": (child_start - started) / 1e6})
    last = max(gates.values())
    return {
        "events": observed, "dependency_edges": edges,
        "last_required_services": sorted(name for name, timestamp in gates.items() if timestamp == last),
        "last_required_engine_offset_ms": (last - started) / 1e6,
    }


def verify_containers(command, env, expected, topology):
    ids = run([*command, "ps", "--all", "--quiet"], env).split()
    if len(ids) != len(SERVICES):
        raise ValueError("wrong number of containers")
    containers = json.loads(run([*DOCKER, "inspect", *ids], env))
    seen = set()
    for container in containers:
        config, state = container["Config"], container["State"]
        name = config["Labels"]["com.docker.compose.service"]
        if name in seen or name not in expected or container["Image"] != expected[name]["id"] or container["RestartCount"] != 0:
            raise ValueError("invalid measured image or lifecycle")
        seen.add(name)
        if name == MIGRATOR:
            if state["Status"] != "exited" or state["ExitCode"] != 0:
                raise ValueError("migration container did not complete successfully")
        elif state["Status"] != "running" or (name in HEALTHY and state["Health"]["Status"] != "healthy"):
            raise ValueError("required service lost readiness")
        if name in HEALTHY:
            verify_health_config(config["Healthcheck"], topology[name]["healthcheck"])
    if seen != SERVICES:
        raise ValueError("wrong service identities")


def verify_health_config(actual, policy):
    for config_key, key in (("Interval", "interval"), ("Timeout", "timeout"), ("StartPeriod", "start_period")):
        if actual.get(config_key, 0) != int(policy.get(key, "0s").removesuffix("s")) * 10**9:
            raise ValueError("container health timing differs from Compose")
    # Compose's rendered config escapes shell dollars for round-tripping.
    test = [part.replace("$$", "$") for part in policy["test"]]
    if actual["Test"] != test or actual["Retries"] != policy["retries"]:
        raise ValueError("container health probe differs from Compose")
    if actual.get("StartInterval", 0) != 0:
        raise ValueError("unexpected configured container start interval")


def engine_events(project, env, started, finished):
    raw = run([*DOCKER, "events", "--since", str(started // 10**9),
               "--until", str((finished + 10**9 - 1) // 10**9),
               "--filter", "type=container", "--filter", f"label=com.docker.compose.project={project}",
               "--format", "{{json .}}"], env)
    return raw


def sample(study_env, empty_env, compose_file, project, port, expected, migrations, result):
    env = study_env | {"CONTAINER_PREFIX": project, "NGINX_HTTP_PORT": str(port)}
    command = compose(project, empty_env, compose_file)
    if resources(project, env):
        raise ValueError("study project already owns resources")
    started_setup = time.monotonic()
    _, active = configuration(command, env, project)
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
        attempts, statuses = full_probe(port, started + DEADLINE_SECONDS)
        result["readiness_ms"] = (time.monotonic() - started) * 1000
        finished_wall = time.time_ns()
        result["probe_attempts"] = attempts
        result["probe_statuses"] = statuses

        result["stage"] = "validate_trace"
        verify_containers(command, env, expected, active)
        migration_id = run([*command, "ps", "--all", "--quiet", MIGRATOR], env).strip()
        logs = run([*DOCKER, "logs", migration_id], env)
        applied = [line.removeprefix("Applying /migrations/") for line in logs.splitlines()
                   if line.startswith("Applying /migrations/")]
        if applied != migrations:
            raise ValueError("migration list differs from checkout")
        raw = engine_events(project, env, started_wall, finished_wall)
        result.update(event_trace(raw, started_wall, finished_wall, active))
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
        if isinstance(error, ValueError):
            result["reason"] = str(error)
    finally:
        cleanup = time.monotonic()
        result["cleanup_ok"] = False
        run([*command, "down", "--volumes", "--timeout", "15"], env, 75)
        if resources(project, env):
            raise ValueError("study project cleanup left resources")
        result["cleanup_ok"] = True
        result["cleanup_ms"] = (time.monotonic() - cleanup) * 1000



def paired_schedule():
    for index in range(STARTS):
        for position, arm in enumerate(ARMS if index % 2 == 0 else ARMS[::-1]):
            yield index, position, arm


def health_fixture(policy, image, scenario):
    test = ["CMD-SHELL", "test -f /tmp/probe-ready"]
    ready = {"delayed": "sleep 8; touch /tmp/probe-ready; ",
             "steady": "touch /tmp/probe-ready; "}.get(scenario, "")
    if scenario == "timeout":
        test = ["CMD-SHELL", "exec sleep 30"]
    probe = {key: value for key, value in policy.items() if key != "test"} | {"test": test}
    parent = {"image": image, "network_mode": "none",
              "entrypoint": ["/bin/sh", "-c", ready + "exec sleep 600"], "healthcheck": probe}
    child = {"image": image, "network_mode": "none", "entrypoint": ["/bin/sh", "-c", "exec sleep 600"],
             "depends_on": {"parent": {"condition": "service_healthy"}}}
    return {"services": {"parent": parent, "child": child}}


def inspect_control(container, env):
    value, = json.loads(run([*DOCKER, "inspect", container], env))
    return value


def health_evidence(raw, started, finished, health):
    events = []
    for line in raw.splitlines():
        event = json.loads(line)
        name = event["Actor"]["Attributes"].get("com.docker.compose.service")
        action = event["Action"]
        timestamp = event["timeNano"]
        if name in ("parent", "child") and started <= timestamp <= finished and (
            action == "start" or action.startswith("health_status: ")
        ):
            events.append({"service": name, "action": action, "offset_ms": (timestamp - started) / 1e6})
    def first(name, action):
        return next((row["offset_ms"] for row in events if row["service"] == name and row["action"] == action), None)
    logs = []
    for probe in health["Log"]:
        timestamp = datetime.fromisoformat(probe["Start"]).timestamp() * 1e9
        duration = datetime.fromisoformat(probe["End"]) - datetime.fromisoformat(probe["Start"])
        logs.append({"start_offset_ms": (timestamp - started) / 1e6,
                     "duration_ms": duration.total_seconds() * 1000, "exit_code": probe["ExitCode"],
                     "timed_out": "Health check exceeded timeout" in probe["Output"]})
    return {"events": events, "probe_history": logs, "failing_streak": health["FailingStreak"],
            "parent_start_ms": first("parent", "start"), "child_start_ms": first("child", "start"),
            "parent_healthy_ms": first("parent", "health_status: healthy"),
            "parent_unhealthy_ms": first("parent", "health_status: unhealthy")}


def check_health_control(result):
    scenario = result["scenario"]
    start, healthy, unhealthy, child = (result[key] for key in
        ("parent_start_ms", "parent_healthy_ms", "parent_unhealthy_ms", "child_start_ms"))
    if start is None or result["compose_elapsed_ms"] > COMPOSE_WAIT_SECONDS * 1000:
        raise ValueError("control missed the Compose wait bound or parent start")
    logs = result["probe_history"]
    if scenario in ("delayed", "steady"):
        if (result["compose_exit_code"] != 0 or healthy is None or child is None
                or not result["child_running"] or not start <= healthy <= child):
            raise ValueError("dependent did not wait for a successful readiness check")
        if scenario == "delayed":
            if healthy - start < 8000 or unhealthy is not None or not logs or logs[-1]["exit_code"] != 0:
                raise ValueError("delayed readiness was not observed")
            return
        injected = result["failure_injected_ms"]
        trailing = [probe for probe in logs if probe["start_offset_ms"] >= injected]
        if unhealthy is None or not healthy <= injected < unhealthy or result["failing_streak"] != 3:
            raise ValueError("steady failure threshold did not trigger")
        if (len(trailing) != 3 or any(probe["exit_code"] == 0 or probe["timed_out"] for probe in trailing)
                or not any(probe["exit_code"] == 0 and probe["start_offset_ms"] < injected for probe in logs)):
            raise ValueError("steady transition does not show a success followed by three ordinary failed checks")
        return
    if result["compose_exit_code"] == 0 or child is not None or result["child_running"] or healthy is not None:
        raise ValueError("a never-ready parent allowed startup")
    if unhealthy is None or not start < unhealthy <= COMPOSE_WAIT_SECONDS * 1000 or result["failing_streak"] != 3:
        raise ValueError("permanent failure did not reach unhealthy before the wait bound")
    if len(logs) < 3 or any(probe["exit_code"] == 0 for probe in logs):
        raise ValueError("permanent failure lacks failed probe evidence")
    blocking = scenario == "timeout"
    if any(probe["timed_out"] != blocking for probe in logs):
        raise ValueError("health check timeout did not match the scenario")
    if blocking and any(not 4900 <= probe["duration_ms"] <= 7500 for probe in logs):
        raise ValueError("blocking probe exceeded the registered timeout tolerance")


def run_health_control(directory, env, empty_env, project, policy, image, result):
    fixture = directory / (project + ".json")
    model = health_fixture(policy, image["reference"], result["scenario"])
    fixture.write_text(json.dumps(model))
    command = compose(project, empty_env, fixture)
    if resources(project, env):
        raise ValueError("control project already owns resources")
    started = time.monotonic()
    started_wall = time.time_ns()
    try:
        try:
            run([*command, "up", "--detach", "--no-build", "--pull", "never",
                 "--wait", "--wait-timeout", str(COMPOSE_WAIT_SECONDS)], env, DEADLINE_SECONDS)
            result["compose_exit_code"] = 0
        except subprocess.CalledProcessError as error:
            result["compose_exit_code"] = error.returncode
        result["compose_elapsed_ms"] = (time.monotonic() - started) * 1000
        parent = run([*command, "ps", "--all", "--quiet", "parent"], env).strip()
        child = run([*command, "ps", "--all", "--quiet", "child"], env).strip()
        parent_info = inspect_control(parent, env)
        if parent_info["Image"] != image["id"]:
            raise ValueError("health control used a different image")
        verify_health_config(parent_info["Config"]["Healthcheck"], model["services"]["parent"]["healthcheck"])
        result["child_running"] = bool(child and inspect_control(child, env)["State"]["Running"])
        if result["scenario"] == "steady" and result["compose_exit_code"] == 0:
            run([*DOCKER, "exec", parent, "rm", "/tmp/probe-ready"], env, 10)
            result["failure_injected_ms"] = (time.time_ns() - started_wall) / 1e6
            deadline = time.monotonic() + COMPOSE_WAIT_SECONDS
            while time.monotonic() < deadline:
                parent_info = inspect_control(parent, env)
                if parent_info["State"]["Health"]["Status"] == "unhealthy":
                    break
                time.sleep(0.5)
            else:
                raise TimeoutError("healthy parent did not become unhealthy")
        finished = time.time_ns()
        raw = engine_events(project, env, started_wall, finished)
        result.update(health_evidence(raw, started_wall, finished, parent_info["State"]["Health"]))
        if result["parent_unhealthy_ms"] is not None and result["parent_start_ms"] is not None:
            result["first_unhealthy_from_parent_start_ms"] = result["parent_unhealthy_ms"] - result["parent_start_ms"]
            if "failure_injected_ms" in result:
                result["first_unhealthy_from_injection_ms"] = result["parent_unhealthy_ms"] - result["failure_injected_ms"]
        check_health_control(result)
        result["outcome"] = "passed"
    except (TimeoutError, subprocess.TimeoutExpired) as error:
        result.update(outcome="timeout", error_type=type(error).__name__,
                      failure_elapsed_ms=(time.monotonic() - started) * 1000)
    except (subprocess.CalledProcessError, ValueError, KeyError) as error:
        result.update(outcome="failed", error_type=type(error).__name__)
        if isinstance(error, ValueError):
            result["reason"] = str(error)
    finally:
        result["cleanup_ok"] = False
        run([*command, "down", "--volumes", "--timeout", "15"], env, 75)
        if resources(project, env):
            raise ValueError("health control cleanup left resources")
        result["cleanup_ok"] = True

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
    summary = {}
    for arm in ARMS:
        members = [row for row in rows if row["arm"] == arm]
        summary[arm] = summarize(members) | {
            "blocks": [summarize(members[index:index + BLOCK_SIZE])
                       for index in range(0, len(members), BLOCK_SIZE)],
        }
    complete = all(arm["complete"] == STARTS for arm in summary.values())
    ratio = summary["candidate"]["p95_ms"] / summary["control"]["p95_ms"] if complete else None
    report["summary"] = summary | {"cohort_complete": complete, "candidate_over_control_p95": ratio,
                                   "timing_threshold_met": ratio is not None and ratio <= 0.7,
                                   "controls_passed": len(report["controls"]) == 8
                                   and all(row.get("outcome") == "passed" and row.get("cleanup_ok")
                                           for row in report["controls"])}
    pending = path.with_suffix(".tmp")
    pending.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    pending.replace(path)


def study(path, empty_env, baseline):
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
    on_disk = Path("docker-compose.yml")
    compose_files = {"control": baseline, "candidate": on_disk}
    report = {
        "schema_version": 2, "planned_starts_per_arm": STARTS, "block_size": BLOCK_SIZE, "cohort": cohort,
        "baseline_sha": BASELINE,
        "compose_sha256": {arm: hashlib.sha256(file.read_bytes()).hexdigest() for arm, file in compose_files.items()},
        "runner": {"label": "ubuntu-latest", "architecture": platform.machine(), "cpus": os.cpu_count(),
                   "memory_bytes": os.sysconf("SC_PHYS_PAGES") * os.sysconf("SC_PAGE_SIZE"),
                   "image": os.environ.get("ImageVersion")},
        "profile": "production-compose-smoke-minimum-postgres",
        "public_paths": PATHS, "public_probe_interval_seconds": PROBE_SECONDS,
        "compose_wait_timeout_seconds": COMPOSE_WAIT_SECONDS, "start_deadline_seconds": DEADLINE_SECONDS,
        "expected_migrations": migrations, "setup": {}, "samples": [], "controls": [],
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
        if baseline.read_text() != run(["git", "show", f"{BASELINE}:docker-compose.yml"], env):
            raise ValueError("control does not match registered baseline")
        model, active = configuration(command, prep_env, prep)
        control_model, control = configuration(compose(prep, empty_env, baseline), prep_env, prep)
        verify_config_delta(control_model, model)
        report["topology"] = {name: {
            "depends_on": {dependency: spec.get("condition") for dependency, spec in service.get("depends_on", {}).items()},
            "healthcheck": service.get("healthcheck"),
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
        for index, position, arm in paired_schedule():
            project = f"{cohort}-{index:02}-{position}"
            port = unique_port(used)
            row = {"index": index, "position": position, "arm": arm, "block": index // BLOCK_SIZE,
                   "project": project, "loopback_port": port, "stage": "setup"}
            report["samples"].append(row)
            try:
                sample(env, empty_env, compose_files[arm], project, port, images, migrations, row)
            finally:
                write_report(path, report)
        report["stage"] = "health_controls"
        with TemporaryDirectory(prefix="nwstartup-controls-") as directory:
            for index, scenario in enumerate(("delayed", "permanent", "timeout", "steady")):
                for arm, topology in zip(ARMS, (control, active)):
                    row = {"arm": arm, "scenario": scenario}
                    report["controls"].append(row)
                    try:
                        run_health_control(Path(directory), env, empty_env, f"{cohort}-control-{index}-{arm}",
                                           topology["gateway"]["healthcheck"], images["postgres"], row)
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
    return 0 if report["summary"]["cohort_complete"] and report["summary"]["controls_passed"] else 1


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
    def rejected(check, *args):
        try:
            check(*args)
        except ValueError:
            return
        raise AssertionError(f"{check.__name__} accepted the negative control")

    schedule = list(paired_schedule())
    assert len(schedule) == 80
    for index in range(STARTS):
        assert tuple(arm for pair, _, arm in schedule if pair == index) == (ARMS if index % 2 == 0 else ARMS[::-1])
    dependency = {"gateway": {"depends_on": {"agent-service": {"condition": "service_healthy"}}}}
    valid = trace + [event("gateway", "start", 2)]
    assert len(event_trace("\n".join(valid), 1, 4, dependency)["dependency_edges"]) == 1
    rejected(event_trace, "\n".join(trace + [event("gateway", "start", 1)]), 1, 4, dependency)

    policy = {"test": ["CMD", "curl"], "interval": "15s", "timeout": "5s", "retries": 3}
    before = {"services": {service: {"healthcheck": dict(policy)} for service in GRACE_SERVICES}}
    after = {"services": {service: {"healthcheck": dict(policy, start_period="15s")} for service in GRACE_SERVICES}}
    verify_config_delta(before, after)
    after["services"]["gateway"]["healthcheck"]["interval"] = "1s"
    rejected(verify_config_delta, before, after)

    probe = {"exit_code": 1, "timed_out": False, "duration_ms": 10}
    failed = {"scenario": "permanent", "parent_start_ms": 0, "parent_healthy_ms": None,
              "parent_unhealthy_ms": 45000, "child_start_ms": None, "compose_elapsed_ms": 46000,
              "compose_exit_code": 1, "child_running": False, "failing_streak": 3,
              "probe_history": [probe] * 3}
    check_health_control(failed)
    rejected(check_health_control, failed | {"child_start_ms": 40000})
    blocking = failed | {"scenario": "timeout", "probe_history": [probe | {"timed_out": True, "duration_ms": 5000}] * 3}
    check_health_control(blocking)
    rejected(check_health_control, blocking | {"probe_history": [probe] * 3})
    steady = failed | {"scenario": "steady", "compose_exit_code": 0, "parent_healthy_ms": 5000,
                       "child_start_ms": 5400, "child_running": True, "failure_injected_ms": 6000,
                       "probe_history": [probe | {"exit_code": 0, "start_offset_ms": 5000}]
                       + [probe | {"start_offset_ms": when} for when in (20000, 35000, 50000)]}
    check_health_control(steady)
    rejected(check_health_control, steady | {"probe_history": steady["probe_history"][:-1]})
    report = {"samples": [row | {"arm": arm, "readiness_ms": row["readiness_ms"] * (0.7 if arm == "candidate" else 1)}
                          for arm in ARMS for row in rows],
              "controls": [{"outcome": "passed", "cleanup_ok": True}] * 8}
    with TemporaryDirectory() as directory:
        write_report(Path(directory) / "report.json", report)
    assert report["summary"]["controls_passed"] and report["summary"]["timing_threshold_met"]
    assert all(len(report["summary"][arm]["blocks"]) == 5 for arm in ARMS)
    print("Image-present readiness summary, pairing, dependency and failure self-checks passed.")



def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", type=Path)
    parser.add_argument("--empty-env", type=Path)
    parser.add_argument("--control-compose", type=Path)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not args.report or not args.control_compose or not args.empty_env or args.empty_env.read_bytes() != b"":
        parser.error("--report, --control-compose, and --empty-env pointing to an empty file are required")

    def interrupt(_signum, _frame):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, interrupt)
    return study(args.report, args.empty_env, args.control_compose)


if __name__ == "__main__":
    raise SystemExit(main())
