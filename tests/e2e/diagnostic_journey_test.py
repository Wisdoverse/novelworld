"""Offline checks; CI also supplies an isolated disposable PostgreSQL."""
import copy
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from datetime import datetime, timezone
import importlib.util
import json
import math
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock
import uuid


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("diagnostic_journey", Path(__file__).with_name("diagnostic_journey.py"))
CONTROL = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CONTROL)
RUNNER_SPEC = importlib.util.spec_from_file_location("live_deepseek_journey", Path(__file__).with_name("live_deepseek_journey.py"))
RUNNER = importlib.util.module_from_spec(RUNNER_SPEC)
RUNNER_SPEC.loader.exec_module(RUNNER)
BUDGET_SPEC = importlib.util.spec_from_file_location("journey_probe_budget", ROOT / "infra/docker/diagnostic_budget.py")
BUDGET = importlib.util.module_from_spec(BUDGET_SPEC)
BUDGET_SPEC.loader.exec_module(BUDGET)


class DiagnosticJourneyTest(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="nwq-registration-")
        self.addCleanup(self.temporary.cleanup)
        self.directory = Path(self.temporary.name)
        self.output = self.directory / "output"
        self.output.mkdir(mode=0o700)
        self.profile = json.loads((ROOT / CONTROL.PROFILE_PATH).read_bytes())
        self.base = self.directory / "base.env"
        self.candidate = self.directory / "candidate.env"
        self.base.write_bytes(b"test-base")
        self.candidate.write_bytes(b"test-candidate")
        self.registration_file = self.directory / "registration.json"
        self.now = datetime(2030, 1, 1, tzinfo=timezone.utc)
        budget_id = str(uuid.uuid4())
        self.value = {
            "schema": CONTROL.REGISTRATION_SCHEMA, "budget_id": budget_id,
            "hypothesis": "Synthetic offline registration validation",
            "candidate_git_sha": "a" * 40,
            "base_manifest_sha256": CONTROL.digest(self.base.read_bytes()),
            "candidate_manifest_sha256": CONTROL.digest(self.candidate.read_bytes()),
            "base_application_image_ids": {key: "sha256:" + "a" * 64 for key in CONTROL.APP_KEYS},
            "candidate_application_image_ids": {key: "sha256:" + "b" * 64 for key in CONTROL.APP_KEYS},
            "profile_sha256": CONTROL.digest((ROOT / CONTROL.PROFILE_PATH).read_bytes()),
            "product_fixture_sha256": CONTROL.digest((ROOT / "tests/e2e/fixtures/h4-journey-v1.json").read_bytes()),
            "prompt_schema_identities": {"canon_prompt": "test-version"},
            "limits": {"profile": CONTROL.PROFILE, "max_attempts": 5,
                       "max_tokens": 20000000, "max_cost_micro_cny": 35000000,
                       "expires_at": "2030-01-01T01:00:00Z"},
            "output_dir": str(self.output),
            "ledger_path": str(self.directory / (budget_id + ".jsonl")),
        }

    def test_projection_recovery_observes_unrounded_deadline(self):
        deadline = 100.0
        query = "SELECT memory_projection_status FROM world_turns WHERE id = 'pending-id'"
        database_error = RuntimeError("synthetic read failure")
        for label, clocks, statuses, waits, expected in (
            ("exact", [deadline, deadline], ["saved"], 0, 90000),
            ("round up inside", [99.0, 99.9996], ["saved"], 0, 90000),
            ("round down outside", [99.0, 100.0004], ["saved"], 0, None),
            ("adjacent inside", [99.0, math.nextafter(deadline, -math.inf)], ["saved"], 0, 90000),
            ("adjacent outside", [99.0, math.nextafter(deadline, math.inf)], ["saved"], 0, None),
            ("late admitted read", [deadline, 100.001], ["saved"], 0, None),
            ("expired entry", [100.001, 100.001], [], 0, None),
            ("pending then saved", [10.0, 11.0, 11.3], ["pending", "saved"], 1, 1300),
            ("persistent pending", [99.0, 100.0, 101.0, 101.0], ["pending", "pending"], 2, None),
            ("skipped", [10.0, 10.1], ["skipped"], 0, None),
            ("missing", [10.0, 10.1], [""], 0, None),
            ("database error", [10.0], [database_error], 0, database_error),
        ):
            with self.subTest(case=label):
                journey = object.__new__(RUNNER.Journey)
                calls = mock.Mock()
                journey.db_scalar = calls.db_scalar
                calls.db_scalar.side_effect = statuses
                with mock.patch.object(RUNNER.time, "monotonic", side_effect=clocks) as clock, \
                     mock.patch.object(RUNNER.time, "sleep", side_effect=calls.sleep):
                    if expected is database_error:
                        with self.assertRaises(RuntimeError) as raised:
                            journey.wait_for_projection_saved("pending-id", 10.0)
                        self.assertIs(raised.exception, database_error)
                    elif expected is None:
                        with self.assertRaises(RUNNER.QualificationFailure) as raised:
                            journey.wait_for_projection_saved("pending-id", 10.0)
                        self.assertEqual(str(raised.exception), "pending_projection_recovery_timeout")
                    else:
                        self.assertEqual(journey.wait_for_projection_saved("pending-id", 10.0), expected)
                expected_calls = []
                for index in range(len(statuses)):
                    expected_calls.append(mock.call.db_scalar(query))
                    if index < waits:
                        expected_calls.append(mock.call.sleep(1))
                self.assertEqual(calls.mock_calls, expected_calls)
                self.assertEqual(clock.call_count, len(clocks))

    def test_v2_final_world_view_capture_is_exact_private_and_bounded(self):
        view = {"session": {"turn_number": 12}, "world_state": {"state": {"threads": {"x": {"origin": "player"}}}}}
        def make_journey(output, prospective_summary):
            journey = object.__new__(RUNNER.Journey)
            journey.prospective_summary = prospective_summary
            journey.output = output
            journey.private_report = {}
            return journey

        legacy = make_journey(self.directory / "legacy", False)
        legacy.output.mkdir(mode=0o700)
        with mock.patch.object(RUNNER.diagnostic, "canonical") as canonical:
            legacy.capture_final_world_view(view)
        canonical.assert_not_called()
        self.assertEqual(list(legacy.output.iterdir()), [])
        self.assertEqual(legacy.private_report, {})

        journey = make_journey(self.output, True)
        payload = CONTROL.canonical(view) + b"\n"
        journey.capture_final_world_view(view)
        captured = journey.output / "final-world-view.json"
        self.assertEqual(captured.read_bytes(), payload)
        self.assertEqual(captured.stat().st_mode & 0o777, 0o600)
        self.assertEqual(journey.private_report["final_world_view"], {"sha256": CONTROL.digest(payload), "byte_count": len(payload)})
        with self.assertRaises(FileExistsError):
            journey.capture_final_world_view(view)
        self.assertEqual(captured.read_bytes(), payload)
        self.assertEqual(journey.private_report["final_world_view"]["byte_count"], len(payload))

        exact = self.directory / "exact"
        exact.mkdir(mode=0o700)
        exact_journey = make_journey(exact, True)
        with mock.patch.object(RUNNER.diagnostic, "canonical", return_value=b"x" * (4 * 1024 * 1024 - 1)):
            exact_journey.capture_final_world_view(view)
        self.assertEqual((exact / "final-world-view.json").stat().st_size, 4 * 1024 * 1024)
        self.assertEqual(exact_journey.private_report["final_world_view"]["byte_count"], 4 * 1024 * 1024)

        oversized = self.directory / "oversized"
        oversized.mkdir(mode=0o700)
        oversized_journey = make_journey(oversized, True)
        with mock.patch.object(RUNNER.diagnostic, "canonical", return_value=b"x" * (4 * 1024 * 1024)):
            with self.assertRaises(RUNNER.QualificationFailure) as rejected:
                oversized_journey.capture_final_world_view(view)
        self.assertEqual(rejected.exception.args[0], "final_world_view_oversized")
        self.assertEqual(list(oversized.iterdir()), [])
        self.assertEqual(oversized_journey.private_report, {})

        failed = self.directory / "writer-failure"
        failed.mkdir(mode=0o700)
        failed_journey = make_journey(failed, True)
        with mock.patch.object(RUNNER, "write_private", side_effect=OSError("synthetic")) as writer:
            with self.assertRaises(OSError):
                failed_journey.capture_final_world_view(view)
        writer.assert_called_once()
        self.assertEqual(failed_journey.private_report, {})

    def test_diagnostic_response_log_retention_uses_existing_collection_path(self):
        def make_journey(name, registered=True):
            output = self.directory / name
            output.mkdir(mode=0o700)
            journey = object.__new__(RUNNER.Journey)
            journey.prefix = "synthetic"
            journey.output = output
            journey.diagnostic_registration = object() if registered else None
            journey.expected_model = "deepseek-v4-flash"
            journey.response_model_observations = []
            journey.response_model_log_prefixes = {}
            journey.private_report = {}
            return journey

        journey = make_journey("response-logs")
        output = journey.output
        calls = []
        observed = json.dumps({"fields": {
            "message": "LLM response model observed", "provider": "deepseek",
            "configured_model": "deepseek-v4-flash", "response_model": "deepseek-v4-flash",
            "operation": "chat", "mode": "stream"
        }})

        def evidence(command):
            calls.append(command)
            return "a" * 64 if command[1] == "inspect" else observed

        journey.evidence_command = evidence
        journey.collect_response_models("base", services=("user-service",))
        artifact = output / "diagnostic-log-base-user-service.log"
        payload = observed.encode()
        self.assertEqual(artifact.read_bytes(), payload)
        self.assertEqual(artifact.stat().st_mode & 0o777, 0o600)
        self.assertEqual(journey.private_report["response_model_logs"][0], {
            "phase": "base", "service": "user-service", "container_id": "a" * 64,
            "artifact": artifact.name, "byte_count": len(payload),
            "sha256": CONTROL.digest(payload),
            "format": "utf8_decoded_stripped_stdout",
        })
        self.assertEqual(len(calls), 2)
        self.assertEqual(journey.response_model_observations[0]["response_model"], "deepseek-v4-flash")

        with mock.patch.object(RUNNER, "unseen_response_models",
                               side_effect=RUNNER.QualificationFailure("synthetic_parser_failure")):
            with self.assertRaises(RUNNER.QualificationFailure):
                journey.collect_response_models("candidate-agent-before-restart", services=("agent-service",))
        parser_artifact = output / "diagnostic-log-candidate-agent-before-restart-agent-service.log"
        self.assertTrue(parser_artifact.is_file())
        self.assertEqual(len(journey.private_report["response_model_logs"]), 2)

        journey.collect_response_models("candidate-final", services=("user-service",))
        self.assertTrue((output / "diagnostic-log-candidate-final-user-service.log").is_file())
        self.assertEqual(len(journey.response_model_observations), 1)
        self.assertEqual(journey.response_model_log_prefixes["user-service"], ("a" * 64, journey.response_model_observations[:1]))
        journey.evidence_command = lambda command: "b" * 64 if command[1] == "inspect" else observed
        journey.collect_response_models("diagnostic-terminal", services=("user-service",))
        self.assertEqual(len(journey.response_model_observations), 2)
        self.assertEqual(journey.response_model_log_prefixes["user-service"], ("b" * 64, journey.response_model_observations[1:]))
        self.assertEqual(journey.private_report["response_model_logs"][-1]["container_id"], "b" * 64)
        with self.assertRaises(RUNNER.QualificationFailure):
            journey.collect_response_models("base", services=("user-service",))
        self.assertEqual(artifact.read_bytes(), payload)

        ordinary = make_journey("ordinary", registered=False)
        ordinary.evidence_command = evidence
        ordinary.collect_response_models("base", services=("novel-service",))
        self.assertEqual(list(ordinary.output.iterdir()), [])
        self.assertNotIn("response_model_logs", ordinary.private_report)

        exact = make_journey("exact-logs")
        exact.evidence_command = lambda command: "a" * 64 if command[1] == "inspect" else "x" * (4 * 1024 * 1024)
        exact.collect_response_models("base", services=("user-service",))
        self.assertEqual((exact.output / "diagnostic-log-base-user-service.log").stat().st_size, 4 * 1024 * 1024)
        self.assertEqual(exact.private_report["response_model_logs"][0]["byte_count"], 4 * 1024 * 1024)

        oversized = make_journey("oversized-logs")
        oversized.evidence_command = lambda command: "a" * 64 if command[1] == "inspect" else "x" * (4 * 1024 * 1024 + 1)
        with self.assertRaises(RUNNER.QualificationFailure):
            oversized.collect_response_models("base", services=("user-service",))
        self.assertEqual(list(oversized.output.iterdir()), [])
        self.assertNotIn("response_model_logs", oversized.private_report)

        failed = make_journey("writer-failure")
        failed.evidence_command = evidence
        with mock.patch.object(RUNNER, "write_private", side_effect=OSError("private")) as writer:
            with self.assertRaises(RUNNER.QualificationFailure):
                failed.collect_response_models("base", services=("user-service",))
        writer.assert_called_once()
        self.assertEqual(failed.private_report["response_model_collection_errors"], {
            "base": ["user-service:response_model_log_capture_failed"]
        })

        read_failed = make_journey("read-failure")
        def failing_evidence(command):
            if command[1] == "inspect":
                return "a" * 64
            raise RUNNER.QualificationFailure("docker_logs_failed")
        read_failed.evidence_command = failing_evidence
        with self.assertRaises(RUNNER.QualificationFailure):
            read_failed.collect_response_models("base", services=("user-service",))
        self.assertEqual(list(read_failed.output.iterdir()), [])

        fsync_failed = make_journey("fsync-failure")
        fsync_failed.evidence_command = evidence
        with mock.patch.object(RUNNER.os, "fsync", side_effect=OSError("sync")):
            with self.assertRaises(RUNNER.QualificationFailure):
                fsync_failed.collect_response_models("base", services=("user-service",))
        self.assertTrue((fsync_failed.output / "diagnostic-log-base-user-service.log").exists())
        self.assertNotIn("response_model_logs", fsync_failed.private_report)

        for phase, ticks, exists in (("before", [10], False), ("after", [9, 10], True)):
            with self.subTest(deadline=phase):
                expired = make_journey("deadline-" + phase)
                expired.diagnostic_evidence_deadline = 10
                expired.evidence_command = evidence
                with mock.patch.object(RUNNER.time, "monotonic", side_effect=ticks):
                    with self.assertRaises(RUNNER.QualificationFailure):
                        expired.collect_response_models("base", services=("user-service",))
                self.assertEqual((expired.output / "diagnostic-log-base-user-service.log").exists(), exists)
                self.assertNotIn("response_model_logs", expired.private_report)
                self.assertEqual(expired.private_report["response_model_collection_errors"], {
                    "base": ["user-service:diagnostic_observability_timeout"]
                })

        public_journey = self.journey()
        baseline_public = public_journey.public_report()
        public_journey.private_report.update(journey.private_report)
        self.assertEqual(public_journey.public_report(), baseline_public)
        self.assertNotIn("response_model_logs", json.dumps(public_journey.public_report()))

    def test_response_model_collection_requires_ordered_prefixes(self):
        for registered, include_embedding in ((False, False), (True, True)):
            with self.subTest(registered=registered, embedding=include_embedding):
                journey = self.journey()
                if not registered:
                    journey.diagnostic_registration = None
                journey.four_layer = include_embedding
                journey.embedding_config = {"provider": "openai", "model": "embedding-model"}
                model = journey.expected_model
                service = "narrative-service"
                other = "agent-service"

                def marker(**change):
                    return json.dumps({"fields": {
                        "message": "LLM response model observed", "provider": "deepseek",
                        "configured_model": model, "response_model": model,
                        "operation": "narrative_transition", "mode": "sync",
                    } | change})

                def snapshot(name, *lines, history=None, best_effort=False):
                    history = history or {service: ("a" * 64, lines)}
                    expected = {}
                    for owner, (identifier, records) in history.items():
                        container = f"{journey.prefix}-{owner}"
                        expected[("docker", "inspect", "--format", "{{.Id}}", container)] = identifier
                        expected[("docker", "logs", container)] = "\n".join(records)

                    def evidence(command):
                        return expected.pop(tuple(command))

                    with mock.patch.object(journey, "evidence_command", side_effect=evidence):
                        journey.collect_response_models(name, services=history, best_effort=best_effort)
                    self.assertFalse(expected)

                a, b = marker(), marker(mode="stream")
                snapshot("prefix-base", a)
                metric = self.directory / "prefix-success.prom"
                metric.write_text(
                    'novelworld_llm_requests_total{contract="llm-observability-v1",'
                    f'service="{service}",provider="deepseek",model="{model}",'
                    'operation="narrative_transition",mode="sync",status="success"} 1\n'
                )
                rewrite = marker(response_model="rewritten-model")
                with self.assertRaisesRegex(RUNNER.QualificationFailure, "response_model_not_allowed"):
                    RUNNER.verify_response_models(ROOT, [("snapshot", metric)],
                                                  RUNNER.response_models_from_logs(rewrite, service, expected_model=model),
                                                  [model], expected_model=model)
                with self.assertRaisesRegex(RUNNER.QualificationFailure, "response_model_collection_failed"):
                    snapshot("prefix-model-rewrite", rewrite)
                self.assertEqual(journey.private_report["response_model_collection_errors"]["prefix-model-rewrite"],
                                 [f"{service}:response_model_log_prefix_changed"])
                self.assertEqual(RUNNER.verify_response_models(
                    ROOT, [("snapshot", metric)], journey.response_model_observations, [model], expected_model=model
                )["successful_calls"], 1)
                if registered:
                    self.assertEqual(
                        (journey.output / f"diagnostic-log-prefix-model-rewrite-{service}.log").read_text(),
                        rewrite,
                    )

                snapshot("prefix-unchanged", "arbitrary non-marker line", a)
                snapshot("prefix-duplicate-and-extend", a, a, b)
                original = list(journey.response_model_observations)
                self.assertEqual([row["mode"] for row in original], ["sync", "sync", "stream"])
                for name, records, error in (
                    ("short", (rewrite,), "response_model_log_rewound"),
                    ("reorder", (b, a, a), "response_model_log_prefix_changed"),
                    ("rewrite-tail", (rewrite, a, b, b), "response_model_log_prefix_changed"),
                    ("parse-first", (rewrite, a, marker(mode="invalid")), "response_model_marker_invalid"),
                ):
                    snapshot("prefix-" + name, *records, best_effort=True)
                    self.assertEqual(journey.private_report["response_model_collection_errors"]["prefix-" + name],
                                     [f"{service}:{error}"])
                    self.assertEqual(journey.response_model_observations, original)
                    self.assertEqual(journey.private_report["response_model_marker_counts"]["prefix-" + name], 0)

                embedding = marker(operation="embedding", provider="openai",
                                   configured_model="embedding-model", response_model="embedding-model")
                snapshot("prefix-best-effort", history={
                    service: ("a" * 64, (rewrite, a, b, b)),
                    other: ("c" * 64, (embedding, a)),
                }, best_effort=True)
                self.assertEqual(journey.private_report["response_model_collection_errors"]["prefix-best-effort"],
                                 [f"{service}:response_model_log_prefix_changed"])
                self.assertEqual(journey.private_report["response_model_marker_counts"]["prefix-best-effort"],
                                 2 if include_embedding else 1)
                snapshot("prefix-recovered", a, a, b, b)
                self.assertEqual(journey.response_model_observations[-1],
                                 RUNNER.response_models_from_logs(b, service, expected_model=model)[0])
                self.assertEqual(journey.private_report["response_model_marker_counts"]["prefix-recovered"], 1)

                snapshot("prefix-reset-empty", history={service: ("b" * 64, ())})
                snapshot("prefix-reset-next", history={service: ("b" * 64, (b,))})
                snapshot("prefix-reset-unchanged", history={service: ("b" * 64, (b,))})
                counts = journey.private_report["response_model_marker_counts"]
                self.assertEqual([counts[name] for name in (
                    "prefix-reset-empty", "prefix-reset-next", "prefix-reset-unchanged"
                )], [0, 1, 0])

    def load(self, value=None, approved=None, *, root=ROOT):
        value = self.value if value is None else value
        encoded = CONTROL.canonical(value)
        self.registration_file.write_bytes(encoded)
        self.registration_file.chmod(0o600)
        return CONTROL.load_registration(
            self.registration_file, approved or CONTROL.digest(encoded), root=root,
            git_sha="a" * 40, output=self.output, base_manifest=self.base,
            candidate_manifest=self.candidate,
            prompt_schema_identities={"canon_prompt": "test-version"}, now=self.now,
        )

    def v4_value(self):
        value = copy.deepcopy(self.value)
        value.update(
            schema=CONTROL.REGISTRATION_SCHEMA_V4,
            network_subnet=None,
            profile_sha256=CONTROL.digest((ROOT / CONTROL.PROFILE_PATH_V2).read_bytes()),
            product_fixture_sha256=CONTROL.digest(
                (ROOT / "tests/e2e/fixtures/h4-journey-v2.json").read_bytes()
            ),
        )
        value["limits"]["profile"] = CONTROL.PROFILE_V2
        return value

    def v5_value(self):
        value = self.v4_value()
        value.update(
            schema=CONTROL.REGISTRATION_SCHEMA_V5,
            profile_sha256=CONTROL.digest((ROOT / CONTROL.PROFILE_PATH_V3).read_bytes()),
        )
        value["limits"]["profile"] = CONTROL.PROFILE_V3
        return value

    def v6_value(self):
        value = self.v5_value()
        value.update(
            schema=CONTROL.REGISTRATION_SCHEMA_V6,
            profile_sha256=CONTROL.digest((ROOT / CONTROL.PROFILE_PATH_V4).read_bytes()),
        )
        value["limits"]["profile"] = CONTROL.PROFILE_V4
        return value

    def v7_value(self):
        value = self.v6_value()
        value["schema"] = CONTROL.REGISTRATION_SCHEMA_V7
        value["limits"]["max_cost_micro_cny"] = 10000000
        value["infrastructure"] = {
            "images": {key: "registry.invalid/repair@sha256:" + marker * 64
                       for key, marker in (("POSTGRES_IMAGE", "c"), ("NGINX_IMAGE", "d"),
                                           ("EMBEDDING_IMAGE", "e"))},
            "evidence_sha256": {key: "f" * 64 for key in BUDGET.INFRASTRUCTURE_KEYS},
            "risk_review_sha256": "1" * 64,
        }
        return value

    def test_v7_authenticates_deployment_and_preserves_the_compiled_v4_budget(self):
        value = self.v7_value()
        registration = self.load(value)
        legacy = self.v6_value()
        legacy["limits"]["max_cost_micro_cny"] = 10000000
        old = self.load(legacy)
        self.assertEqual(registration.binding, old.binding)
        self.assertEqual(registration.environment(), old.environment())
        self.assertEqual(registration.profile, old.profile)
        self.assertEqual(registration.profile_raw, (ROOT / CONTROL.PROFILE_PATH_V4).read_bytes())
        self.assertEqual(registration.infrastructure_images, value["infrastructure"]["images"])
        self.assertNotEqual(registration.infrastructure_images["EMBEDDING_IMAGE"],
                            registration.profile["embedding_runtime_image"])
        self.assertEqual(CONTROL.product_fixture(value["schema"]),
                         CONTROL.product_fixture(CONTROL.REGISTRATION_SCHEMA_V6))
        for amount in (0, 9999999, 10000000):
            bounded = copy.deepcopy(value)
            bounded["limits"]["max_cost_micro_cny"] = amount
            self.load(bounded)
        for amount in (-1, True, 10000001, 35000000):
            invalid = copy.deepcopy(value)
            invalid["limits"]["max_cost_micro_cny"] = amount
            with self.subTest(amount=amount), self.assertRaises(CONTROL.DiagnosticFailure):
                self.load(invalid)
        for schema in (CONTROL.REGISTRATION_SCHEMA, CONTROL.REGISTRATION_SCHEMA_V2,
                       CONTROL.REGISTRATION_SCHEMA_V3, CONTROL.REGISTRATION_SCHEMA_V4,
                       CONTROL.REGISTRATION_SCHEMA_V5, CONTROL.REGISTRATION_SCHEMA_V6):
            with self.subTest(legacy=schema), self.assertRaises(CONTROL.DiagnosticFailure):
                self.load({**value, "schema": schema})

    def test_v7_rejects_missing_mutable_malformed_and_changed_infrastructure(self):
        value = self.v7_value()
        approved = CONTROL.digest(CONTROL.canonical(value))
        for path, replacement in (
            (("infrastructure",), None),
            (("infrastructure", "images"), {}),
            (("infrastructure", "images", "EMBEDDING_IMAGE"), "registry.invalid/repair:latest"),
            (("infrastructure", "images", "EMBEDDING_IMAGE"), "a" * 513 + "@sha256:" + "a" * 64),
            (("infrastructure", "evidence_sha256"), {}),
            (("infrastructure", "evidence_sha256", "NGINX_IMAGE"), "F" * 64),
            (("infrastructure", "risk_review_sha256"), False),
            (("infrastructure", "risk_review_sha256"), ""),
        ):
            invalid = copy.deepcopy(value)
            target = invalid
            for key in path[:-1]:
                target = target[key]
            target[path[-1]] = replacement
            with self.subTest(path=path), self.assertRaises(CONTROL.DiagnosticFailure):
                self.load(invalid)
        for path in ((), ("infrastructure",), ("infrastructure", "images"),
                     ("infrastructure", "evidence_sha256")):
            invalid = copy.deepcopy(value)
            target = invalid
            for key in path:
                target = target[key]
            target["override"] = "a" * 64
            with self.subTest(extra=path), self.assertRaises(CONTROL.DiagnosticFailure):
                self.load(invalid)
        invalid = copy.deepcopy(value)
        del invalid["infrastructure"]
        with self.assertRaises(CONTROL.DiagnosticFailure):
            self.load(invalid)
        invalid = copy.deepcopy(value)
        invalid["infrastructure"]["risk_review_sha256"] = "2" * 64
        with self.assertRaises(CONTROL.DiagnosticFailure) as changed:
            self.load(invalid, approved)
        self.assertEqual(changed.exception.code, "diagnostic_registration_digest_mismatch")

    def test_v7_release_carrier_binds_budget_and_fences_missing_or_replaced_registration(self):
        registration = self.load(self.v7_value())
        profile = (ROOT / CONTROL.PROFILE_PATH_V4).read_text()
        state = self.directory / "release-state"
        state.mkdir(mode=0o700)
        environment = {**os.environ, **registration.environment()}

        def invoke(action, *, raw=registration.encoded, sha=registration.sha256, env=environment,
                   captured=True, paths=()):
            binding = (["--registration-json", raw.decode(), "--registration-sha256", sha]
                       if captured else [])
            return subprocess.run([sys.executable, "-B", str(ROOT / "infra/docker/diagnostic_budget.py"),
                                   profile, action, str(state), "nwq-abcdef1234", *binding, *paths],
                                  env=env, capture_output=True, timeout=10)

        capture_paths = (str(self.registration_file), registration.sha256, str(ROOT))
        result = invoke("capture-registration", captured=False, paths=capture_paths)
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stdout, registration.encoded)
        for mutation in (
            {"LLM_DIAGNOSTIC_BUDGET_ID": str(uuid.uuid4())},
            {"LLM_DIAGNOSTIC_BUDGET_LIMITS": CONTROL.canonical({
                **registration.value["limits"], "max_cost_micro_cny": 9999999}).decode()},
        ):
            with self.subTest(budget=mutation):
                refused = invoke("capture-registration", captured=False, paths=capture_paths,
                                 env={**environment, **mutation})
                self.assertNotEqual(refused.returncode, 0)
                self.assertEqual(refused.stdout, b"")
                self.assertNotIn(str(self.registration_file).encode(), refused.stderr)
        for mode in (0o644, 0o400):
            self.registration_file.chmod(mode)
            self.assertNotEqual(invoke("capture-registration", captured=False,
                                      paths=capture_paths).returncode, 0)
        self.registration_file.chmod(0o600)
        link = self.directory / "linked-registration.json"
        link.symlink_to(self.registration_file)
        self.assertNotEqual(invoke("capture-registration", captured=False,
                                  paths=(str(link), *capture_paths[1:])).returncode, 0)
        for action in ("adopt", "provision-start", "provision-complete", "preflight", "upgrade", "rollback"):
            with self.subTest(action=action):
                self.assertEqual(invoke(action).returncode, 0)
        marker = state / "diagnostic-provisioning.json"
        original = marker.read_bytes()
        self.assertEqual(json.loads(original)["registration_sha256"], registration.sha256)
        self.assertNotEqual(invoke("preflight", captured=False).returncode, 0)
        replacement = registration.value
        replacement["infrastructure"]["risk_review_sha256"] = "2" * 64
        raw = CONTROL.canonical(replacement)
        self.assertNotEqual(invoke("preflight", raw=raw, sha=CONTROL.digest(raw)).returncode, 0)
        self.assertEqual(marker.read_bytes(), original)
        self.assertEqual(list(self.output.iterdir()), [])

    def test_v7_release_requires_the_approved_capture_before_cold_adoption(self):
        journey = self.journey(self.v7_value())

        def git_only(command, **_):
            if command[:2] == ["git", "clone"]:
                Path(command[-1]).mkdir()
            elif command[:2] != ["git", "checkout"]:
                raise AssertionError("unexpected subprocess")
            return ""

        with mock.patch.object(RUNNER, "run", side_effect=git_only):
            journey.prepare_runtime()
        self.addCleanup(journey.runtime_temp.cleanup)
        self.assertEqual(journey.compose_env["RELEASE_DIAGNOSTIC_REGISTRATION_SHA256"],
                         journey.diagnostic_registration.sha256)
        self.assertNotIn("RELEASE_DIAGNOSTIC_REGISTRATION_SHA256",
                         RUNNER.qualification_environment(ROOT, {
                             "RELEASE_DIAGNOSTIC_REGISTRATION_SHA256": "f" * 64}))
        source = journey.release_tool.read_text()
        functions = source[source.index("diagnostic_value() {\n"):
                           source.index("\ndiagnostic_preflight()")]
        script = """set -euo pipefail
repo_root=$TEST_ROOT; secrets_file="$repo_root/.env"; state_dir=$TEST_STATE
qualification_scope=true; qualification_project=$TEST_PROJECT
diagnostic_loaded=false; diagnostic_enabled=false; diagnostic_registration_args=()
die() { exit 1; }
""" + functions + "\nload_diagnostic_mode\ndiagnostic adopt\n"
        harness = journey.release_tool.parent / "capture-test.sh"
        RUNNER.write_private(harness, script.encode())
        environment = {**journey.compose_env, **journey.diagnostic_registration.environment(),
                       "TEST_ROOT": str(journey.runtime_root), "TEST_STATE": str(journey.release_state),
                       "TEST_PROJECT": journey.project}

        def invoke(env=environment):
            return subprocess.run(["bash", str(harness)], env=env, capture_output=True, timeout=10)

        self.assertEqual(invoke().returncode, 0)
        captured = journey.release_tool.parent / "diagnostic-registration.json"
        encoded = captured.read_bytes()
        for sha in ("", "f" * 64):
            with self.subTest(sha=sha):
                self.assertNotEqual(invoke({**environment,
                    "RELEASE_DIAGNOSTIC_REGISTRATION_SHA256": sha}).returncode, 0)
        captured.unlink()
        self.assertNotEqual(invoke().returncode, 0)
        RUNNER.write_private(captured, encoded)
        captured.chmod(0o644)
        self.assertNotEqual(invoke().returncode, 0)
        captured.chmod(0o600)
        changed = journey.diagnostic_registration.value
        changed["infrastructure"]["risk_review_sha256"] = "2" * 64
        captured.write_bytes(CONTROL.canonical(changed))
        self.assertNotEqual(invoke().returncode, 0)
        captured.write_bytes(b"[" * 2000 + b"0" + b"]" * 2000)
        refused = invoke()
        self.assertNotEqual(refused.returncode, 0)
        self.assertNotIn(b"Traceback", refused.stderr)
        self.assertFalse((journey.release_state / "diagnostic-provisioning.json").exists())
        self.assertEqual(list(self.output.iterdir()), [])

    def test_v6_selects_only_current_flash_with_frozen_limits_and_fixture(self):
        value = self.v6_value()
        registration = self.load(value)
        self.assertEqual(registration.binding["contract"], CONTROL.CONTRACT_V2)
        self.assertEqual(registration.binding["profile"], CONTROL.PROFILE_V4)
        self.assertEqual(registration.profile["model"], CONTROL.CURRENT_MEMORY_MODEL)
        self.assertEqual(registration.environment()["LLM_DIAGNOSTIC_PROFILE"], CONTROL.PROFILE_V4)
        self.assertEqual(CONTROL.product_fixture(CONTROL.REGISTRATION_SCHEMA_V6),
                         CONTROL.product_fixture(CONTROL.REGISTRATION_SCHEMA_V5))
        old = self.load(self.v5_value()).profile.copy()
        old.update(profile=CONTROL.PROFILE_V4, model=CONTROL.CURRENT_MEMORY_MODEL)
        self.assertEqual(registration.profile, old)
        self.assertEqual(CONTROL.affected_application_images([CONTROL.PROFILE_PATH_V4.as_posix()]),
                         CONTROL.APP_KEYS - {"GATEWAY_IMAGE", "FRONTEND_IMAGE"})
        for schema, path, profile in (
            (CONTROL.REGISTRATION_SCHEMA, CONTROL.PROFILE_PATH, CONTROL.PROFILE),
            (CONTROL.REGISTRATION_SCHEMA_V4, CONTROL.PROFILE_PATH_V2, CONTROL.PROFILE_V2),
            (CONTROL.REGISTRATION_SCHEMA_V5, CONTROL.PROFILE_PATH_V3, CONTROL.PROFILE_V3),
        ):
            with self.subTest(schema=schema):
                invalid = copy.deepcopy(value)
                invalid.update(profile_sha256=CONTROL.digest((ROOT / path).read_bytes()))
                invalid["limits"]["profile"] = profile
                with self.assertRaises(CONTROL.DiagnosticFailure):
                    self.load(invalid)
                invalid = copy.deepcopy(value)
                invalid["schema"] = schema
                if schema == CONTROL.REGISTRATION_SCHEMA:
                    invalid.pop("network_subnet")
                with self.assertRaises(CONTROL.DiagnosticFailure):
                    self.load(invalid)
        invalid = copy.deepcopy(value)
        invalid.pop("network_subnet")
        with self.assertRaises(CONTROL.DiagnosticFailure):
            self.load(invalid)
        invalid = copy.deepcopy(value)
        invalid["schema"] = "vision-journey-registration-v7"
        with self.assertRaises(CONTROL.DiagnosticFailure):
            self.load(invalid)

    def test_v6_rejects_model_thinking_and_embedding_identity_drift(self):
        source_root = self.directory / "source-root"
        profile_path = source_root / CONTROL.PROFILE_PATH_V4
        profile_path.parent.mkdir(parents=True)
        fixture_path = source_root / CONTROL.product_fixture(CONTROL.REGISTRATION_SCHEMA_V6)
        fixture_path.parent.mkdir(parents=True)
        fixture_path.write_bytes((ROOT / CONTROL.product_fixture(CONTROL.REGISTRATION_SCHEMA_V6)).read_bytes())
        original = json.loads((ROOT / CONTROL.PROFILE_PATH_V4).read_bytes())
        for field, replacement in (
            ("model", CONTROL.MEMORY_MODEL),
            ("thinking_enabled", True),
            ("embedding_dimensions", 1536),
            ("embedding_provider", "openai"),
            ("embedding_model_revision", "0" * 40),
            ("embedding_probe_image", "nginx:alpine@sha256:" + "0" * 64),
        ):
            with self.subTest(field=field):
                altered = {**original, field: replacement}
                raw = CONTROL.canonical(altered)
                profile_path.write_bytes(raw)
                value = self.v6_value()
                value["profile_sha256"] = CONTROL.digest(raw)
                with self.assertRaises(CONTROL.DiagnosticFailure) as invalid:
                    self.load(value, root=source_root)
                self.assertEqual(invalid.exception.code, "diagnostic_profile_mismatch")

    def test_historical_profile_and_product_bytes_stay_frozen(self):
        for path, expected in (
            (CONTROL.PROFILE_PATH, "a589b4cb0e4968f5624f8d4039c262ab330ecd5f9524204b39cfa868c8257839"),
            (CONTROL.PROFILE_PATH_V2, "6cee114e4008b250e2d00d629c938dd245027d5245437b1f2cbdeb81c4bdffbc"),
            (CONTROL.PROFILE_PATH_V3, "1ff657e8dbe753cd7b7202400fe71ee0d4be13eaeac526d4733a74647cecb4db"),
            (CONTROL.PROFILE_PATH_V4, "7ba857fd01e4c6333d9b9bf90211ed40633b18cdfbef7c48cc3c9c046baf1ebe"),
            (Path("tests/e2e/fixtures/h4-journey-v1.json"), "e01d35e1bdad197876aefce1ae32f43dc93be185f9987c247ef2525c8ed0f9a9"),
            (Path("tests/e2e/fixtures/h4-journey-v2.json"), "e020028f99d8da474d2698d10cf3cae6e96e645e8ed3b15ea4c4cdcf49d9c551"),
        ):
            with self.subTest(path=path):
                self.assertEqual(CONTROL.digest((ROOT / path).read_bytes()), expected)

    def test_registration_preserves_exact_environment_and_immutable_value(self):
        registration = self.load()
        environment = registration.environment()
        self.assertEqual(environment["LLM_DIAGNOSTIC_BUDGET_ID"], self.value["budget_id"])
        self.assertEqual(environment["LLM_DIAGNOSTIC_PROFILE"], CONTROL.PROFILE)
        self.assertEqual(json.loads(environment["LLM_DIAGNOSTIC_BUDGET_LIMITS"]), self.value["limits"])
        modified = registration.value
        modified["limits"]["max_attempts"] = 100
        self.assertEqual(registration.value, self.value)
        self.assertNotIn("api_key", CONTROL.canonical(registration.value).decode())

    def test_v4_binds_embedding_profile_and_reconciles_zero_output_receipt(self):
        value = self.v4_value()
        registration = self.load(value)
        self.assertEqual(registration.binding, {
            "contract": CONTROL.CONTRACT_V2,
            "profile": CONTROL.PROFILE_V2,
            "profile_sha256": value["profile_sha256"],
            "budget_id": value["budget_id"],
        })
        self.assertEqual(registration.environment()["LLM_DIAGNOSTIC_PROFILE"], CONTROL.PROFILE_V2)
        self.assertEqual(registration.profile["model"], CONTROL.MEMORY_MODEL)
        attempt = str(uuid.uuid4())
        receipt = {
            "budget_id": value["budget_id"], "attempt_id": attempt, "ordinal": 1,
            "operation": "embedding", "output_limit": 0,
            "reservation_tokens": 8192, "reservation_cost_micro_cny": 8192,
            "settled": True, "settlement_model": "text-embedding-3-small",
            "input_tokens": 3, "output_tokens": 0, "cached_input_tokens": None,
        }
        budget = {
            **registration.binding,
            "max_attempts": 5, "max_tokens": 20000000,
            "max_cost_micro_cny": 35000000, "expires_at": "2030-01-01T01:00:00Z",
            "charged_attempts": 1, "charged_tokens": 3,
            "charged_cost_micro_cny": 3, "sealed": True,
        }
        self.assertEqual(
            CONTROL.reconcile_snapshot(registration, {"budget": budget, "receipts": [receipt]}),
            {"charged": {"attempts": 1, "tokens": 3, "cost_micro_cny": 3},
             "settled_attempts": 1, "unresolved_attempts": 0, "sealed": True},
        )
        metrics = self.directory / "embedding.prom"
        labels = ('service="agent-service",provider="openai",'
                  'model="text-embedding-3-small"')
        metrics.write_text(
            f'novelworld_embedding_attempts_total{{{labels},status="success"}} 1\n'
            f'novelworld_embedding_requests_total{{{labels},status="success"}} 1\n'
            f'novelworld_embedding_tokens_total{{{labels},type="input"}} 3\n'
            f'novelworld_embedding_billable_tokens_total{{{labels},'
            'class="uncached_input",usage_key="test"} 3\n'
        )
        summary = RUNNER.summarize_metrics(
            ROOT, [("embedding", metrics)], include_embedding=True
        )
        CONTROL.reconcile_metrics(
            registration, {"budget": budget, "receipts": [receipt]}, summary
        )
        started = (
            f'novelworld_embedding_requests_started_total{{{labels}}} 2\n'
        ).encode()
        self.assertEqual(
            RUNNER.provider_started_delta(
                ROOT, b"", started, service="agent-service", operation="embedding"
            ),
            2,
        )
        self.assertEqual(
            RUNNER.provider_started_delta(
                ROOT, b"", started, service="agent-service", include_embedding=True
            ),
            2,
        )
        for field, replacement in (
            ("settlement_model", CONTROL.MODEL),
            ("output_limit", 1),
            ("reservation_tokens", 8191),
        ):
            invalid = copy.deepcopy(receipt)
            invalid[field] = replacement
            with self.assertRaises(CONTROL.DiagnosticFailure):
                CONTROL.reconcile_snapshot(
                    registration, {"budget": budget, "receipts": [invalid]}
                )

    def test_v5_binds_keyless_local_embedding_without_changing_v4(self):
        value = self.v5_value()
        registration = self.load(value)
        self.assertEqual(registration.binding["profile"], CONTROL.PROFILE_V3)
        self.assertEqual(registration.profile["embedding_provider"], "local-tei")
        self.assertEqual(registration.profile["embedding_dimensions"], 1024)
        self.assertEqual(registration.profile["embedding_storage_dimensions"], 1536)
        self.assertEqual(
            registration.profile["embedding_model_revision"],
            "97b0c614be4d77ee51c0cef4e5f07c00f9eb65b3",
        )
        self.assertEqual(self.load(self.v4_value()).binding["profile"], CONTROL.PROFILE_V2)

        journey = object.__new__(RUNNER.Journey)
        journey.diagnostic_registration = registration
        journey.internal_service_token = "synthetic-internal-token"
        journey.prefix = "nwq-abcdef1234"
        journey.diagnostic_seal_attempted = False
        captured = []

        def owner_control(command, *, stdin, **_kwargs):
            captured.append((command, stdin.decode()))
            return CONTROL.canonical({"binding": registration.binding, "sealed": True})

        with mock.patch.object(
            RUNNER.diagnostic, "bounded_command", side_effect=owner_control
        ):
            journey.diagnostic_owner_control(seal=True)
        self.assertIn(
            "X-LLM-Budget-Contract: " + CONTROL.CONTRACT_V2,
            captured[0][1],
        )

    def test_embedding_config_and_four_layer_log_marker_are_strict_and_secret_free(self):
        path = self.directory / "embedding.json"
        config = {
            "provider": "openai", "api_url": "https://api.openai.com",
            "model": "text-embedding-3-small", "api_key": "synthetic-test-key",
        }
        path.write_text(json.dumps(config))
        self.assertEqual(RUNNER.load_embedding_config(path), config)
        config["model"] = "other"
        path.write_text(json.dumps(config))
        with self.assertRaises(RUNNER.QualificationFailure):
            RUNNER.load_embedding_config(path)

        trace_id = str(uuid.uuid4())
        marker = json.dumps({
            "fields": {"message": "memory lifecycle context selected",
                       "short": 10, "mid": 5, "long": 1, "permanent": 10},
            "span": {"trace_id": trace_id},
        })
        self.assertEqual(RUNNER.selected_layers_from_logs(marker, trace_id), {
            "short": 10, "mid": 5, "long": 1, "permanent": 10,
        })
        with self.assertRaises(RUNNER.QualificationFailure):
            RUNNER.selected_layers_from_logs(marker, str(uuid.uuid4()))

        embedding_marker = json.dumps({"fields": {
            "message": "LLM response model observed", "provider": "openai",
            "configured_model": "text-embedding-3-small",
            "response_model": "text-embedding-3-small", "operation": "embedding",
            "mode": "sync",
        }})
        observations = RUNNER.response_models_from_logs(
            embedding_marker,
            "agent-service",
            expected_embedding_model="text-embedding-3-small",
        )
        self.assertEqual(len(observations), 1)
        self.assertEqual(observations[0]["response_model"], "text-embedding-3-small")
        embedding_metrics = self.directory / "embedding-model.prom"
        embedding_metrics.write_text(
            'novelworld_embedding_requests_total{service="agent-service",'
            'provider="openai",model="text-embedding-3-small",status="success"} 1\n'
        )
        RUNNER.verify_response_models(
            ROOT,
            [("embedding", embedding_metrics)],
            observations,
            [CONTROL.MODEL],
            expected_embedding_model="text-embedding-3-small",
        )
        with self.assertRaisesRegex(
            RUNNER.QualificationFailure, "response_model_observation_count_mismatch"
        ):
            RUNNER.verify_response_models(
                ROOT,
                [("embedding", embedding_metrics)],
                [],
                [CONTROL.MODEL],
                expected_embedding_model="text-embedding-3-small",
            )
        with self.assertRaises(RUNNER.QualificationFailure):
            RUNNER.response_models_from_logs(
                embedding_marker.replace('"openai"', '"deepseek"'),
                "agent-service",
                expected_embedding_model="text-embedding-3-small",
            )

    def test_four_layer_snapshot_requires_exact_windows_vectors_and_sequences(self):
        scope = [str(uuid.uuid4()) for _ in range(3)]
        mids = [{
            "id": str(uuid.uuid4()), "layer": "mid", "content": f"summary-{index}",
            "importance": 6, "chapter_number": 4,
            "persona_source_chapter_high_water": 4, "embedding_dimensions": None,
        } for index in range(2)]
        longs = [{
            **memory, "id": str(uuid.uuid4()), "layer": "long", "embedding_dimensions": 1536,
        } for memory in mids]
        turns = [{
            "id": str(uuid.uuid4()), "status": "completed", "summary_sequence": sequence,
            "summary_state": "saved" if sequence % 10 == 0 else "none",
            "summary_memory_id": mids[sequence // 10 - 1]["id"] if sequence % 10 == 0 else None,
            "chapter_context": 4, "persona_source_chapter_high_water": 4,
            "reader_identity": "reader", "reader_identity_type": "self",
            "reader_character_id": None,
        } for sequence in range(1, 21)]
        messages = [{
            "id": str(uuid.uuid4()), "turn_id": turn["id"], "role": role,
            "content": f"{role}-{turn['summary_sequence']}", "reader_identity": "reader",
            "chapter_context": 4,
        } for turn in turns for role in ("user", "character")]
        permanent = {
            "id": str(uuid.uuid4()), "layer": "permanent", "content": "fact",
            "importance": 8, "chapter_number": 4,
            "persona_source_chapter_high_water": 4, "embedding_dimensions": None,
        }
        for memory in longs:
            memory["embedding_text"] = "[" + ",".join(["0.1"] * 1536) + "]"
        for memory in [*mids, permanent]:
            memory["embedding_text"] = None
        value = {
            "turns": turns, "messages": messages,
            "memories": [*mids, *longs, permanent],
        }
        journey = object.__new__(RUNNER.Journey)
        journey.db_scalar = lambda _sql: json.dumps(value)
        snapshot = journey.four_layer_snapshot(*scope, 20)
        self.assertEqual(len(snapshot["mid"]), 2)
        self.assertEqual(len(snapshot["long"]), 2)
        self.assertEqual(snapshot["permanent_count"], 1)
        self.assertNotIn("summary-0", json.dumps(snapshot))
        self.assertNotIn("user-1", json.dumps(snapshot))
        messages[0]["content"] = "changed"
        self.assertNotEqual(journey.four_layer_snapshot(*scope, 20), snapshot)
        messages[0]["content"] = "user-1"
        permanent["content"] = "changed"
        self.assertNotEqual(journey.four_layer_snapshot(*scope, 20), snapshot)
        permanent["content"] = "fact"
        longs[0]["embedding_text"] = "[" + ",".join(["0.2"] * 1536) + "]"
        self.assertNotEqual(journey.four_layer_snapshot(*scope, 20), snapshot)
        longs[0]["embedding_text"] = "[" + ",".join(["0.1"] * 1536) + "]"
        turns[0]["persona_source_chapter_high_water"] = 3
        self.assertNotEqual(journey.four_layer_snapshot(*scope, 20), snapshot)
        turns[0]["persona_source_chapter_high_water"] = 4

        value["memories"].remove(longs[-1])
        self.assertIsNone(journey.four_layer_snapshot(*scope, 20))
        value["memories"] = [*mids, *longs, permanent]
        turns[9]["summary_state"] = "unknown"
        with self.assertRaisesRegex(RUNNER.QualificationFailure, "four_layer_summary_terminal"):
            journey.four_layer_snapshot(*scope, 20)
        turns[9]["summary_state"] = "saved"
        turns[0]["summary_sequence"] = 2
        with self.assertRaisesRegex(RUNNER.QualificationFailure, "four_layer_sequence_invalid"):
            journey.four_layer_snapshot(*scope, 20)

    def test_four_layer_continuation_has_one_fixed_monotonic_schedule(self):
        journey = object.__new__(RUNNER.Journey)
        journey.four_layer = True
        seen = []
        journey.internal_character_context = lambda *_: {"world_revision": [0] * 32}
        journey.chat = lambda *args: seen.append(args[-1]) or {"turn_id": str(uuid.uuid4())}
        journey.assert_chat_revision = lambda _turn_id, revision: self.assertEqual(revision, [0] * 32)
        self.assertEqual(journey.continue_chat_to("token", *[str(uuid.uuid4()) for _ in range(3)], 7, 10), 10)
        self.assertEqual(len(seen), 3)
        self.assertIn("第 8 轮", seen[0])
        self.assertIn("第 10 轮", seen[-1])
        with self.assertRaisesRegex(RUNNER.QualificationFailure, "four_layer_schedule_invalid"):
            journey.continue_chat_to("token", *[str(uuid.uuid4()) for _ in range(3)], 60, 61)

    def test_registration_rejects_changed_reviewed_identity(self):
        approved = CONTROL.digest(CONTROL.canonical(self.value))
        for key, replacement in (
            ("candidate_git_sha", "b" * 40), ("budget_id", str(uuid.uuid4())),
            ("profile_sha256", "0" * 64), ("base_manifest_sha256", "0" * 64),
            ("output_dir", str(self.directory)),
        ):
            with self.subTest(key=key):
                value = copy.deepcopy(self.value)
                value[key] = replacement
                with self.assertRaises(CONTROL.DiagnosticFailure):
                    self.load(value, approved)

    def test_registration_rejects_invalid_caps_and_expiry_even_with_matching_hash(self):
        for key, replacement in (
            ("max_attempts", True), ("max_attempts", -1), ("max_attempts", 2001),
            ("max_tokens", 20000001), ("max_cost_micro_cny", 35000001),
            ("expires_at", "2030-01-01T00:00:00Z"),
            ("expires_at", "2030-01-01T04:00:01Z"),
            ("expires_at", "2030-01-01T01:00:00+00:00"),
            ("expires_at", "2030-02-30T01:00:00Z"),
        ):
            with self.subTest(key=key, replacement=replacement):
                value = copy.deepcopy(self.value)
                value["limits"][key] = replacement
                with self.assertRaises(CONTROL.DiagnosticFailure):
                    self.load(value)

    def test_duplicates_nonfinite_unknowns_private_permissions_and_symlinks_fail(self):
        for raw in ('{"a":1,"a":2}', '{"a":NaN}', '{"a":Infinity}'):
            with self.assertRaises(CONTROL.DiagnosticFailure):
                CONTROL.strict_json(raw)
        value = {**self.value, "unexpected": 1}
        with self.assertRaises(CONTROL.DiagnosticFailure):
            self.load(value)
        self.output.chmod(0o755)
        with self.assertRaises(CONTROL.DiagnosticFailure):
            self.load()
        self.output.chmod(0o700)
        linked = self.directory / "linked-output"
        linked.symlink_to(self.output, target_is_directory=True)
        with self.assertRaises(CONTROL.DiagnosticFailure):
            CONTROL.private_path(linked, ROOT, directory=True)

    def test_single_start_race_and_terminal_reuse(self):
        registration = self.load()

        def start(_):
            ledger = CONTROL.DiagnosticLedger(registration)
            try:
                ledger.start()
                return ledger
            except CONTROL.DiagnosticFailure:
                return None

        with ThreadPoolExecutor(max_workers=4) as workers:
            winners = [ledger for ledger in workers.map(start, range(4)) if ledger]
        self.assertEqual(len(winners), 1)
        winners[0].finish(False, ["synthetic_failure"])
        path = Path(self.value["ledger_path"])
        records = [json.loads(line) for line in path.read_text().splitlines()]
        self.assertEqual([record["status"] for record in records], ["Started", "Failed"])
        self.assertEqual(records[0]["registration"], self.value)
        self.assertEqual(path.stat().st_mode & 0o777, 0o600)
        with self.assertRaises(CONTROL.DiagnosticFailure):
            CONTROL.DiagnosticLedger(registration).start()
        with self.assertRaises(CONTROL.DiagnosticFailure):
            self.load()

    def test_abandoned_and_failed_fsync_starts_remain_non_resumable(self):
        registration = self.load()
        ledger = CONTROL.DiagnosticLedger(registration)
        with mock.patch.object(CONTROL.os, "fsync", side_effect=OSError("synthetic")):
            with self.assertRaises(OSError):
                ledger.start()
        self.assertIsNone(ledger.descriptor)
        self.assertTrue(ledger.created)
        with self.assertRaises(CONTROL.DiagnosticFailure):
            CONTROL.DiagnosticLedger(registration).start()
        self.assertTrue(Path(self.value["ledger_path"]).exists())

    def snapshot(self, settled=False):
        registration = self.load()
        row = {"budget_id": self.value["budget_id"], "attempt_id": str(uuid.uuid4()),
               "ordinal": 1, "operation": "setup_connection", "output_limit": 8,
               "reservation_tokens": 1048584, "reservation_cost_micro_cny": 4194400,
               "settled": settled, "settlement_model": CONTROL.MODEL if settled else None,
               "input_tokens": 10 if settled else None, "output_tokens": 2 if settled else None,
               "cached_input_tokens": None}
        budget = {**registration.binding, **{
            key: item for key, item in self.value["limits"].items() if key != "profile"},
            "charged_attempts": 1, "charged_tokens": 12 if settled else 1048584,
            "charged_cost_micro_cny": 64 if settled else 4194400, "sealed": False}
        return registration, {"budget": budget, "receipts": [row]}

    def test_reconcile_metrics_bounds_receipts_against_generation_counters(self):
        registration, snapshot = self.snapshot(settled=True)
        snapshot["budget"]["sealed"] = True

        def metrics(rows):
            totals = {"attempts": len(rows), "tokens.input": 0, "tokens.output": 0,
                      "tokens.cached_input": 0, "billable_tokens.cached_input": 0,
                      "billable_tokens.uncached_input": 0, "billable_tokens.output": 0}
            for row in rows:
                cached = row["cached_input_tokens"] or 0
                totals["tokens.input"] += row["input_tokens"]
                totals["tokens.output"] += row["output_tokens"]
                totals["tokens.cached_input"] += cached
                totals["billable_tokens.cached_input"] += cached
                totals["billable_tokens.uncached_input"] += row["input_tokens"] - cached
                totals["billable_tokens.output"] += row["output_tokens"]
            return {"counter_totals": [
                {"operation": "setup_connection", "provider_model": "deepseek/" + CONTROL.MODEL,
                 "counter": "attempts.requests" if counter == "attempts" else counter,
                 "value": value}
                for counter, value in totals.items()
            ]}

        CONTROL.reconcile_metrics(registration, snapshot, metrics(snapshot["receipts"]))

        second = copy.deepcopy(snapshot["receipts"][0])
        second.update(attempt_id=str(uuid.uuid4()), ordinal=2)
        snapshot["receipts"].append(second)
        snapshot["budget"].update(charged_attempts=2, charged_tokens=24, charged_cost_micro_cny=128)
        first_metrics = metrics([snapshot["receipts"][0]])["counter_totals"]
        second_metrics = metrics([second])["counter_totals"]
        CONTROL.reconcile_metrics(
            registration, snapshot, {"counter_totals": [
                {**left, "value": left["value"] + right["value"]}
                for left, right in zip(first_metrics, second_metrics)
            ]}
        )

        for summary in (
            {"counter_totals": [item for item in metrics(snapshot["receipts"])["counter_totals"]
                                 if item["counter"] != "attempts.requests"]},
            {"counter_totals": [*metrics(snapshot["receipts"])["counter_totals"], {
                "operation": "setup_connection", "provider_model": "deepseek/" + CONTROL.MODEL,
                "counter": "attempts.requests", "value": 3}]},
        ):
            with self.assertRaises(CONTROL.DiagnosticFailure):
                CONTROL.reconcile_metrics(registration, snapshot, summary)

        changed = copy.deepcopy(snapshot)
        changed["receipts"][0]["output_tokens"] += 1
        changed["budget"]["charged_tokens"] += 1
        changed["budget"]["charged_cost_micro_cny"] += 12
        with self.assertRaises(CONTROL.DiagnosticFailure) as mismatch:
            CONTROL.reconcile_metrics(registration, changed, metrics(snapshot["receipts"]))
        self.assertEqual(mismatch.exception.code, "diagnostic_metrics_receipt_mismatch")

        changed = copy.deepcopy(snapshot)
        changed["receipts"][0]["cached_input_tokens"] = 2
        with self.assertRaises(CONTROL.DiagnosticFailure):
            CONTROL.reconcile_metrics(registration, changed, metrics(snapshot["receipts"]))
        CONTROL.reconcile_metrics(registration, changed, metrics(changed["receipts"]))

        # Final PG may contain a late settlement absent from the last scrape.
        with self.assertRaises(CONTROL.DiagnosticFailure):
            CONTROL.reconcile_metrics(registration, snapshot, metrics([second]))
        _, unresolved = self.snapshot()
        unresolved["budget"]["sealed"] = True
        with self.assertRaises(CONTROL.DiagnosticFailure) as pending:
            CONTROL.reconcile_metrics(registration, unresolved, metrics([second]))
        self.assertEqual(pending.exception.code, "diagnostic_metrics_receipts_unresolved")

        changed = copy.deepcopy(snapshot)
        changed["receipts"][0]["operation"] = "unknown_operation"
        with self.assertRaises(CONTROL.DiagnosticFailure):
            CONTROL.reconcile_metrics(registration, changed, metrics(snapshot["receipts"]))

        empty = copy.deepcopy(snapshot)
        empty["receipts"] = []
        empty["budget"].update(charged_attempts=0, charged_tokens=0, charged_cost_micro_cny=0)
        CONTROL.reconcile_metrics(registration, empty, {"counter_totals": []})
        with self.assertRaises(CONTROL.DiagnosticFailure):
            CONTROL.reconcile_metrics(registration, empty, {
                "counter_totals": [{
                    "operation": "setup_connection", "provider_model": "deepseek/" + CONTROL.MODEL,
                    "counter": "attempts.requests", "value": 1,
                }]
            })

    def test_exact_charges_and_one_time_late_settlement(self):
        registration, before = self.snapshot()
        before["budget"]["sealed"] = True
        unresolved = CONTROL.reconcile_snapshot(registration, before)
        self.assertEqual(unresolved["unresolved_attempts"], 1)
        after = copy.deepcopy(before)
        after["receipts"][0].update(settled=True, settlement_model=CONTROL.MODEL,
                                      input_tokens=10, output_tokens=2, cached_input_tokens=3)
        after["budget"].update(charged_tokens=12, charged_cost_micro_cny=64, sealed=True)
        settled = CONTROL.reconcile_snapshot(registration, after, before)
        self.assertEqual(settled["charged"], {"attempts": 1, "tokens": 12, "cost_micro_cny": 64})
        self.assertEqual(settled["unresolved_attempts"], 0)
        self.assertEqual(CONTROL.reconcile_snapshot(registration, after, after), settled)
        with self.assertRaises(CONTROL.DiagnosticFailure):
            CONTROL.reconcile_snapshot(registration, before, after)

    def test_sealed_budget_cannot_gain_a_new_reservation(self):
        registration, after = self.snapshot()
        after["budget"]["sealed"] = True
        before = copy.deepcopy(after)
        before["receipts"] = []
        before["budget"].update(charged_attempts=0, charged_tokens=0, charged_cost_micro_cny=0)
        with self.assertRaises(CONTROL.DiagnosticFailure) as rejected:
            CONTROL.reconcile_snapshot(registration, after, before)
        self.assertEqual(rejected.exception.code, "diagnostic_reservation_after_seal")

    def test_receipt_corruption_reset_refill_and_identity_drift_fail(self):
        registration, before = self.snapshot(settled=True)
        mutations = [
            lambda s: s["receipts"].clear(),
            lambda s: s["receipts"].append(copy.deepcopy(s["receipts"][0])),
            lambda s: s["receipts"][0].update(ordinal=2),
            lambda s: s["receipts"][0].update(input_tokens=True),
            lambda s: s["receipts"][0].update(settlement_model="deepseek-v4-flash"),
            lambda s: s["receipts"][0].update(cached_input_tokens=11),
            lambda s: s["receipts"][0].update(reservation_tokens=8),
            lambda s: s["receipts"][0].update(output_limit=9),
            lambda s: s["budget"].update(charged_tokens=0),
            lambda s: s["budget"].update(max_attempts=100),
            lambda s: s["budget"].update(expires_at="2030-01-01T02:00:00Z"),
        ]
        for mutate in mutations:
            with self.subTest(mutation=mutate):
                after = copy.deepcopy(before)
                mutate(after)
                with self.assertRaises(CONTROL.DiagnosticFailure):
                    CONTROL.reconcile_snapshot(registration, after, before)

    def test_bounded_command_keeps_input_out_of_argv_and_bounds_output_and_time(self):
        command = [sys.executable, "-c", "import sys; sys.stdout.buffer.write(sys.stdin.buffer.read())"]
        self.assertEqual(CONTROL.bounded_command(command, stdin=b"test-only", maximum=10), b"test-only")
        failed_command = [
            sys.executable,
            "-c",
            "import sys; print('private stderr marker', file=sys.stderr); sys.exit(22)",
        ]
        with self.assertRaises(CONTROL.DiagnosticFailure) as failed:
            CONTROL.bounded_command(failed_command)
        self.assertEqual(failed.exception.code, "diagnostic_command_failed")
        self.assertEqual(failed.exception.exit_code, 22)
        self.assertNotIn("private stderr marker", str(failed.exception))
        with self.assertRaises(CONTROL.DiagnosticFailure) as oversized:
            CONTROL.bounded_command(command, stdin=b"test-only", maximum=3)
        self.assertEqual(oversized.exception.code, "diagnostic_command_output_oversized")
        started = time.monotonic()
        with self.assertRaises(CONTROL.DiagnosticFailure) as timeout:
            CONTROL.bounded_command([sys.executable, "-c", "import time; time.sleep(30)"], timeout=0.3)
        self.assertEqual(timeout.exception.code, "diagnostic_command_timeout")
        self.assertLess(time.monotonic() - started, 2)

    def test_snapshot_command_has_fixed_scope_and_parameterized_read_only_sql(self):
        command, sql = CONTROL.snapshot_command("nwq-abcdef1234", self.value["budget_id"])
        self.assertIn("budget_id=" + self.value["budget_id"], command)
        self.assertNotIn(self.value["budget_id"].encode(), sql)
        self.assertIn(b"REPEATABLE READ READ ONLY", sql)
        self.assertIn(b"lock_timeout = '2s'", sql)
        self.assertIn(b"statement_timeout = '5s'", sql)
        v5_prefix = "nwq-" + "a" * 32
        self.assertIn(
            v5_prefix + "-postgres",
            CONTROL.snapshot_command(v5_prefix, self.value["budget_id"])[0],
        )
        for prefix, identifier in (("novel", self.value["budget_id"]), ("nwq-abcdef1234", "';DROP TABLE users;")):
            with self.assertRaises(CONTROL.DiagnosticFailure):
                CONTROL.snapshot_command(prefix, identifier)

    def test_v5_checkpoint_uses_registration_bound_project(self):
        self.value = self.v5_value()
        journey = self.journey()
        registration = journey.diagnostic_registration
        snapshot = {
            "budget": {
                **registration.binding,
                **{key: value for key, value in self.value["limits"].items()
                   if key != "profile"},
                "charged_attempts": 0,
                "charged_tokens": 0,
                "charged_cost_micro_cny": 0,
                "sealed": False,
            },
            "receipts": [],
        }
        calls = []

        def bounded(command, **_kwargs):
            calls.append(command)
            return CONTROL.canonical(snapshot)

        with mock.patch.object(RUNNER.diagnostic, "bounded_command", side_effect=bounded):
            aggregate = journey.diagnostic_checkpoint("initial")
        self.assertEqual(aggregate["charged"]["attempts"], 0)
        self.assertIn(journey.project + "-postgres", calls[0])

    def journey(self, value=None):
        value = self.value if value is None else value
        for path, marker in ((self.base, "b"), (self.candidate, "a")):
            manifest = {"RELEASE_VERSION": "test", "RELEASE_GIT_SHA": marker * 40,
                        **{key: "registry.invalid/service@sha256:" + marker * 64
                           for key in RUNNER.RELEASE_IMAGE_KEYS}}
            if value["schema"] == CONTROL.REGISTRATION_SCHEMA_V7:
                manifest.update({key: value["infrastructure"]["images"][key]
                                 for key in ("POSTGRES_IMAGE", "NGINX_IMAGE")})
                manifest["REDIS_IMAGE"] = "registry.invalid/redis@sha256:" + "b" * 64
            path.write_text("".join(f"{key}={item}\n" for key, item in manifest.items()))
        value["base_manifest_sha256"] = CONTROL.digest(self.base.read_bytes())
        value["candidate_manifest_sha256"] = CONTROL.digest(self.candidate.read_bytes())
        registration = self.load(value)
        config = self.directory / "config.json"
        config.write_text(json.dumps({"provider": "deepseek", "model": registration.profile["model"],
                                      "thinking_enabled": False, "api_key": "test-only",
                                      "api_url": "https://api.deepseek.com"}))
        config.chmod(0o600)
        return RUNNER.Journey(ROOT, config, self.output, "a" * 40, self.base,
                              self.candidate, None, None, "bash", "Diagnostic",
                              diagnostic_registration=registration)

    def test_local_diagnostic_native_compose_uses_captured_profile_image(self):
        selected = {}
        expected = {}
        thread_limits = {"RAYON_NUM_THREADS": "4", "MKL_NUM_THREADS": "4"}
        for value in (self.v5_value(), self.v6_value(), self.v7_value()):
            journey = self.journey(value)
            # This checks native config only, with synthetic registration data.
            journey.git_sha = RUNNER.git(ROOT, "rev-parse", "HEAD")
            with mock.patch.object(RUNNER.diagnostic, "sync_directory",
                                   wraps=RUNNER.diagnostic.sync_directory) as sync:
                journey.prepare_runtime()
            self.assertEqual(sync.call_args_list, [mock.call(journey.release_tool.parent)]
                             if value["schema"] == CONTROL.REGISTRATION_SCHEMA_V7 else [])
            self.addCleanup(journey.runtime_temp.cleanup)
            profile = journey.release_tool.parents[2] / CONTROL.profile_path(value["schema"])
            image = journey.diagnostic_registration.infrastructure_images["EMBEDDING_IMAGE"]
            name = value["schema"]
            service = json.loads(journey.compose(
                "config", "--format", "json", "embedding"))["services"]["embedding"]
            selected[name + ":journey"] = service["image"]
            if value["schema"] == CONTROL.REGISTRATION_SCHEMA_V7:
                self.assertEqual({key: service["environment"].get(key) for key in thread_limits},
                                 thread_limits)
            source = journey.release_tool.read_text()
            diagnostic_function = source[source.index("diagnostic() {\n"):
                                         source.index("\ndiagnostic_preflight()")]
            compose_function = source[source.index("compose() (\n"):
                                      source.index("\nrequire_empty_qualification_project()")]
            script = """set -euo pipefail
repo_root=$TEST_ROOT; secrets_file="$repo_root/.env"; active_manifest=$TEST_MANIFEST
state_dir=$TEST_STATE; qualification_project=$TEST_PROJECT; qualification_subnet=
cache_mode=postgres; cache_redis_password=; cache_redis_url=memory://
diagnostic_enabled=true; diagnostic_id=$LLM_DIAGNOSTIC_BUDGET_ID
diagnostic_limits=$LLM_DIAGNOSTIC_BUDGET_LIMITS; diagnostic_profile=$LLM_DIAGNOSTIC_PROFILE
diagnostic_registration_args=()
IFS= read -r -d '' diagnostic_helper_source < "$TEST_HELPER" || true
IFS= read -r -d '' diagnostic_profile_source < "$TEST_PROFILE" || true
qualification_scope=true; container_prefix=$TEST_PROJECT; http_bind=127.0.0.1; http_port=18080
compose_project_args=(--project-name "$TEST_PROJECT")
compose_deadline_args=(); compose_profile_args=(); network_overlay_args=()
die() { return 1; }
""" + diagnostic_function + "\n" + compose_function + """
if [[ -n "${RELEASE_DIAGNOSTIC_REGISTRATION_SHA256:-}" ]]; then
  captured=$(diagnostic capture-registration "${TEST_HELPER%/*}/diagnostic-registration.json" \
    "$RELEASE_DIAGNOSTIC_REGISTRATION_SHA256" "$repo_root")
  diagnostic_registration_args=(--registration-json "$captured" \
    --registration-sha256 "$RELEASE_DIAGNOSTIC_REGISTRATION_SHA256")
fi
compose config --format json embedding
"""
            render_environment = {**journey.compose_env, **journey.diagnostic_registration.environment(),
                     "TEST_ROOT": str(journey.runtime_root), "TEST_STATE": str(journey.release_state),
                     "TEST_MANIFEST": str(journey.compose_manifest()), "TEST_PROJECT": journey.project,
                     "TEST_HELPER": str(journey.release_tool.parent / "diagnostic_budget.py"),
                     "TEST_PROFILE": str(profile)}
            rendered = subprocess.run(["bash", "-c", script], capture_output=True, timeout=30,
                                      env=render_environment)
            self.assertEqual(rendered.returncode, 0, "native release config failed")
            service = json.loads(rendered.stdout)["services"]["embedding"]
            selected[name + ":release"] = service["image"]
            expected.update({name + ":journey": image, name + ":release": image})
            if value["schema"] == CONTROL.REGISTRATION_SCHEMA_V7:
                self.assertEqual({key: service["environment"].get(key) for key in thread_limits},
                                 thread_limits)
                RUNNER.git(journey.runtime_root, "checkout", "--detach",
                           "ac04165dd13b210876dcb4d1a736b1c99f128f39")
                service = json.loads(journey.compose(
                    "config", "--format", "json", "embedding"))["services"]["embedding"]
                selected[name + ":base"] = service["image"]
                self.assertEqual({key: service["environment"].get(key) for key in thread_limits},
                                 thread_limits)
                rendered = subprocess.run(["bash", "-c", script], capture_output=True, timeout=30,
                                          env=render_environment)
                self.assertEqual(rendered.returncode, 0, "native baseline release config failed")
                service = json.loads(rendered.stdout)["services"]["embedding"]
                self.assertEqual(service["image"], image)
                self.assertEqual({key: service["environment"].get(key) for key in thread_limits},
                                 thread_limits)
                expected[name + ":base"] = image
            self.assertEqual(RUNNER.git(journey.runtime_root, "status", "--porcelain"), "")
            overlay = journey.release_state / "diagnostic-embedding.compose.json"
            self.assertEqual(journey.private_report["embedding_overlay_sha256"],
                             CONTROL.digest(overlay.read_bytes()))
            profile_bytes, overlay_bytes = profile.read_bytes(), overlay.read_bytes()
            for changed in (profile, overlay):
                changed.write_bytes(b"conflict")
                with mock.patch.object(RUNNER, "run") as docker:
                    with self.assertRaises(RUNNER.QualificationFailure): journey.compose("config", "--quiet")
                    docker.assert_not_called()
                    journey.compose("stop", "--timeout", "5", "embedding")
                    self.assertNotIn(str(overlay), docker.call_args.args[0])
                profile.write_bytes(profile_bytes)
                overlay.write_bytes(overlay_bytes)
            if value["schema"] == CONTROL.REGISTRATION_SCHEMA_V7:
                captured = journey.release_tool.parent / "diagnostic-registration.json"
                self.assertEqual(captured.read_bytes(), journey.diagnostic_registration.encoded)
                self.assertEqual(captured.stat().st_mode & 0o777, 0o600)
                captured.unlink()
                with mock.patch.object(RUNNER, "run") as docker:
                    with self.assertRaises(RUNNER.QualificationFailure):
                        journey.compose("config", "--quiet")
                    docker.assert_not_called()
                    journey.compose("stop", "--timeout", "5", "embedding")
                    self.assertNotIn(str(overlay), docker.call_args.args[0])
        self.assertEqual(selected, expected)
        for explicit in (False, True):
            command = ["docker", "compose", "--project-directory", str(ROOT),
                       "-f", str(ROOT / "docker-compose.yml"), "--env-file", str(ROOT / ".env.example")]
            if explicit:
                command.extend(["--profile", "local-embedding"])
            services = json.loads(RUNNER.run([*command, "config", "--format", "json"],
                env=RUNNER.qualification_environment(ROOT, dict(os.environ))))["services"]
            self.assertEqual("embedding" in services, explicit)
            if explicit:
                self.assertIn(":cpu-1.9.4@sha256:", services["embedding"]["image"])
                self.assertEqual(services["embedding"]["environment"], thread_limits)
                self.assertEqual(float(services["embedding"]["cpus"]), 4)

    def test_embedding_overlay_is_private_pure_and_rejects_conflicts(self):
        state = self.directory / "embedding-state"
        state.mkdir(mode=0o700)
        profile = (ROOT / CONTROL.PROFILE_PATH_V4).read_bytes()
        path = Path(BUDGET.embedding_overlay(profile, state, ROOT))
        self.assertEqual(json.loads(path.read_bytes()), {"services": {"embedding": {
            "image": json.loads(profile)["embedding_runtime_image"]}}})
        self.assertEqual(path.stat().st_mode & 0o777, 0o600)
        original = path.read_bytes()
        inode = path.stat().st_ino
        registered = self.load(self.v6_value())
        completed = subprocess.run([sys.executable, "-c", (ROOT / "infra/docker/diagnostic_budget.py").read_text(),
            profile.decode(), "embedding-overlay", str(state), "nwq-abcdef1234", str(ROOT)],
            env={**os.environ, **registered.environment()}, capture_output=True, timeout=5)
        self.assertEqual(completed.returncode, 0)
        self.assertEqual(completed.stdout.decode().strip(), str(path))
        self.assertEqual(path.stat().st_ino, inode)
        self.assertEqual(list(state.iterdir()), [path])
        for mutation in ("bytes", "oversized", "mode", "symlink", "directory", "fifo"):
            with self.subTest(mutation=mutation):
                path.unlink()
                if mutation == "symlink": path.symlink_to(self.base)
                elif mutation == "directory": path.mkdir()
                elif mutation == "fifo": os.mkfifo(path, 0o600)
                else:
                    path.write_bytes(b"conflict" if mutation == "bytes" else
                                     b"x" * 4097 if mutation == "oversized" else original)
                    path.chmod(0o604 if mutation == "mode" else 0o600)
                with self.assertRaises((BUDGET.Invalid, OSError)):
                    BUDGET.embedding_overlay(profile, state, ROOT)
                if mutation == "directory": path.rmdir(); path.touch(mode=0o600)
        path.unlink()
        state.chmod(0o705)
        with self.assertRaises(BUDGET.Invalid): BUDGET.embedding_overlay(profile, state, ROOT)
        with self.assertRaises(BUDGET.Invalid): BUDGET.embedding_overlay(profile, ROOT, ROOT)
        invalid = json.loads(profile)
        invalid["embedding_runtime_image"] = "registry.invalid/mutable:latest"
        with self.assertRaises(BUDGET.Invalid): BUDGET.embedding_overlay(CONTROL.canonical(invalid), state, ROOT)
        for profile_path in (CONTROL.PROFILE_PATH, CONTROL.PROFILE_PATH_V2):
            self.assertIsNone(BUDGET.embedding_overlay((ROOT / profile_path).read_bytes(),
                                                     self.directory / "absent-state", ROOT))
        self.assertEqual(self.journey().embedding_compose_args(), [])

    def test_null_subnet_local_preflight_prepares_runtime_only_once(self):
        journey = self.journey(self.v6_value())
        journey.git_sha = RUNNER.git(ROOT, "rev-parse", "HEAD")
        native_run = RUNNER.run
        def command(argv, **kwargs):
            if argv[0] == "git": return native_run(argv, **kwargs)
            return "fixture|linux|amd64" if argv[:2] == ["docker", "version"] else ""
        adapter = mock.Mock()
        spec = mock.Mock()
        with mock.patch.object(RUNNER, "run", side_effect=command) as run, \
                mock.patch.object(RUNNER, "docker_inventory_snapshot", return_value={
                    "containers": {}, "volumes": {}, "networks": {}}), \
                mock.patch.object(journey, "validate_release_inputs"), \
                mock.patch.object(journey, "embedding_compose_args", return_value=["-f", "/private/image.json"]), \
                mock.patch.object(journey, "prepare_runtime", wraps=journey.prepare_runtime) as prepare, \
                mock.patch.object(RUNNER.importlib.util, "spec_from_file_location", return_value=spec), \
                mock.patch.object(RUNNER.importlib.util, "module_from_spec", return_value=adapter):
            journey.preflight()
            self.addCleanup(journey.runtime_temp.cleanup)
            runtime = journey.runtime_root
            journey.preflight()
            self.assertEqual(prepare.call_count, 1)
            self.assertEqual(journey.runtime_root, runtime)
            rendered = [call.args[0] for call in run.call_args_list if "--quiet" in call.args[0]]
            for argv in rendered:
                self.assertEqual([argv[i + 1] for i, arg in enumerate(argv) if arg == "-f"],
                                 [str(ROOT / "docker-compose.yml"), "/private/image.json"])
        self.assertEqual(journey.network_compose_args(), [])

    def test_generated_environment_uses_registration_and_strips_ambient_overrides(self):
        journey = self.journey()

        def fake_run(command, **_):
            if command[:2] == ["git", "clone"]:
                Path(command[-1]).mkdir()
            elif command[:2] != ["git", "checkout"]:
                raise AssertionError("unexpected subprocess")
            return ""

        with mock.patch.object(RUNNER, "run", side_effect=fake_run), mock.patch.dict(
            RUNNER.os.environ, {"LLM_DIAGNOSTIC_BUDGET_ID": "untrusted", "LLM_API_KEY": "test-only"}
        ):
            journey.prepare_runtime()
        self.addCleanup(journey.runtime_temp.cleanup)
        environment = dict(line.split("=", 1) for line in (journey.runtime_root / ".env").read_text().splitlines() if line)
        self.assertEqual(environment["LLM_DIAGNOSTIC_BUDGET_ID"], self.value["budget_id"])
        self.assertEqual(environment["LLM_DIAGNOSTIC_PROFILE"], CONTROL.PROFILE)
        self.assertEqual(json.loads(environment["LLM_DIAGNOSTIC_BUDGET_LIMITS"]), self.value["limits"])
        self.assertEqual(environment["LLM_API_KEY"], "")
        self.assertNotIn("LLM_DIAGNOSTIC_BUDGET_ID", journey.compose_env)
        self.assertNotIn("LLM_API_KEY", journey.compose_env)
        self.assertEqual(journey.expected_model, CONTROL.MODEL)
        self.assertFalse(journey.config["thinking_enabled"])
        self.assertEqual(journey.public_report()["report_kind"], "h4-vision-diagnostic-v1")

    def test_vision_public_report_has_bounded_budget_and_no_private_evidence(self):
        journey = self.journey()
        registration, snapshot = self.snapshot(settled=True)
        journey.diagnostic_last_snapshot = snapshot
        journey.internal_service_token = "synthetic-internal-service-token"
        public = journey.public_report()

        self.assertEqual(public["schema_version"], 3)
        self.assertEqual(public["report_kind"], "h4-vision-diagnostic-v1")
        self.assertEqual(public["provider"]["configured_model"], CONTROL.MODEL)
        self.assertFalse(public["thinking_enabled"])
        budget = public["diagnostic_budget"]
        self.assertEqual(
            set(budget),
            {"limits", "charged", "settled_attempts", "unresolved_attempts", "sealed"},
        )
        self.assertEqual(set(budget["limits"]), {"attempts", "tokens", "micro_cny"})
        self.assertEqual(set(budget["charged"]), {"attempts", "tokens", "micro_cny"})
        self.assertEqual(budget["settled_attempts"], 1)
        self.assertEqual(budget["unresolved_attempts"], 0)
        self.assertTrue(budget["sealed"] is False)
        encoded = json.dumps(public, sort_keys=True)
        for private in (
            registration.value["budget_id"],
            journey.internal_service_token,
            snapshot["receipts"][0]["attempt_id"],
        ):
            self.assertNotIn(private, encoded)

    def test_legacy_public_report_shape_remains_unchanged(self):
        self.journey()
        config = self.directory / "legacy-config.json"
        config.write_text(json.dumps({
            "provider": "deepseek",
            "model": RUNNER.EXPECTED_MODEL,
            "thinking_enabled": True,
            "api_key": "test-only",
            "api_url": "https://api.deepseek.com",
        }))
        config.chmod(0o600)
        journey = RUNNER.Journey(
            ROOT, config, self.output, "a" * 40, self.base, self.candidate,
            None, None, "bash", "Diagnostic",
        )
        public = journey.public_report()
        self.assertEqual(public["schema_version"], 2)
        self.assertEqual(public["report_kind"], "h4-journey-qualification-v1")
        self.assertEqual(public["provider"]["configured_model"], RUNNER.EXPECTED_MODEL)
        self.assertNotIn("diagnostic_profile", public)
        self.assertNotIn("thinking_enabled", public)
        self.assertNotIn("diagnostic_budget", public)

    def test_owner_seal_is_once_bounded_and_token_only_in_stdin(self):
        journey = self.journey()
        journey.internal_service_token = "synthetic-internal-control-value"
        response = {"binding": journey.diagnostic_registration.binding, "sealed": True}
        with mock.patch.object(RUNNER.diagnostic, "bounded_command", return_value=CONTROL.canonical(response)) as invoke:
            self.assertEqual(journey.diagnostic_owner_control(seal=True), response)
            command = invoke.call_args.args[0]
            self.assertNotIn(journey.internal_service_token, " ".join(command))
            self.assertIn(journey.internal_service_token.encode(), invoke.call_args.kwargs["stdin"])
            self.assertEqual(invoke.call_args.kwargs["timeout"], 5)
            self.assertEqual(invoke.call_args.kwargs["maximum"], 4096)
            with self.assertRaises(RUNNER.QualificationFailure):
                journey.diagnostic_owner_control(seal=True)
            self.assertEqual(invoke.call_count, 1)

    def terminal_runner(self, journey, *, execute=None, terminal=None, cleanup=None):
        events = []

        def execute_default():
            rows = Path(self.value["ledger_path"]).read_text().splitlines()
            self.assertEqual(json.loads(rows[0])["status"], "Started")
            self.assertEqual(len(rows), 1)
            events.append("execute")
            journey.report["outcome"] = "completed"

        def terminal_default():
            events.append("terminal")
            journey.diagnostic_evidence_durable = True

        def cleanup_default():
            events.append("cleanup")
            journey.report["environment"].update(
                isolated_cleanup_completed=True, existing_user_stack_unchanged=True,
            )

        stack = self.enterContext(RUNNER.contextlib.ExitStack())
        for name, function in (("execute", execute or execute_default),
                               ("diagnostic_terminal", terminal or terminal_default),
                               ("cleanup", cleanup or cleanup_default)):
            stack.enter_context(mock.patch.object(journey, name, side_effect=function))
        return events

    def test_v6_initialization_and_runtime_copy_keep_keyless_embedding_and_current_identity(self):
        self.value = self.v6_value()
        journey = self.journey()
        self.assertTrue(journey.local_embedding)
        self.assertTrue(journey.four_layer)
        self.assertFalse(journey.prospective_summary)
        self.assertEqual(journey.expected_model, CONTROL.CURRENT_MEMORY_MODEL)
        self.assertEqual(journey.project, "nwq-" + journey.diagnostic_registration.sha256[:32])
        self.assertEqual(journey.embedding_config["api_key"], "")
        self.assertEqual(journey.public_report()["report_kind"], "h3-h4-four-layer-diagnostic-v6")
        self.assertEqual(journey.public_report()["provider"]["configured_model"], CONTROL.CURRENT_MEMORY_MODEL)
        self.assertEqual(journey.product_input_path, ROOT / CONTROL.product_fixture(CONTROL.REGISTRATION_SCHEMA_V6))

        def fake_run(command, **_):
            if command[:2] == ["git", "clone"]:
                Path(command[-1]).mkdir()
            elif command[:2] != ["git", "checkout"]:
                raise AssertionError("unexpected subprocess")
            return ""

        with mock.patch.object(RUNNER, "run", side_effect=fake_run):
            journey.prepare_runtime()
        self.addCleanup(journey.runtime_temp.cleanup)
        tool_root = journey.release_tool.parents[2]
        self.assertEqual((tool_root / CONTROL.PROFILE_PATH_V4).read_bytes(),
                         (ROOT / CONTROL.PROFILE_PATH_V4).read_bytes())
        environment = dict(line.split("=", 1) for line in (journey.runtime_root / ".env").read_text().splitlines() if line)
        self.assertEqual(environment["LLM_DIAGNOSTIC_PROFILE"], CONTROL.PROFILE_V4)
        self.assertEqual(environment["EMBEDDING_API_KEY"], "")
        self.assertEqual(environment["LLM_API_KEY"], "")
        with mock.patch.object(RUNNER.diagnostic, "bounded_command") as dispatch:
            invalid = {**journey.config, "model": CONTROL.MEMORY_MODEL}
            journey.config_path.write_text(json.dumps(invalid))
            with self.assertRaises(RUNNER.QualificationFailure):
                RUNNER.load_config(journey.config_path,
                                   expected_model=CONTROL.CURRENT_MEMORY_MODEL, thinking_enabled=False)
            dispatch.assert_not_called()

    def test_v6_prestart_failure_freezes_without_started_or_provider(self):
        self.value = self.v6_value()
        journey = self.journey()
        with mock.patch.object(journey, "prestart_v5", side_effect=RUNNER.QualificationFailure("probe_failed")), \
                mock.patch.object(journey, "prestart_cleanup_v5") as cleanup, \
                mock.patch.object(journey, "execute") as execute, \
                mock.patch.object(journey, "write_report") as report:
            self.assertEqual(RUNNER.run_diagnostic(journey), 1)
        cleanup.assert_called_once()
        execute.assert_not_called()
        report.assert_not_called()
        row = json.loads(Path(self.value["ledger_path"]).read_text())
        self.assertEqual(row["status"], "Frozen")
        self.assertEqual(row["schema"], CONTROL.PRESTART_SCHEMA_V2)
        self.assertEqual(row["failure_codes"], ["probe_failed"])
        self.assertEqual(row["registration_sha256"], journey.diagnostic_registration.sha256)
        with self.assertRaises(CONTROL.DiagnosticFailure):
            self.load()

    def test_v5_prestart_precedes_started_and_failure_freezes_without_provider(self):
        self.value = self.v5_value()
        journey = self.journey()
        self.assertTrue(journey.local_embedding)
        self.assertEqual(journey.project, "nwq-" + journey.diagnostic_registration.sha256[:32])
        self.assertEqual(journey.embedding_config, {
            "provider": "local-tei",
            "api_url": "http://embedding:80",
            "api_key": "",
            "model": "Qwen/Qwen3-Embedding-0.6B",
        })
        self.assertEqual(journey.public_report()["provider"]["embedding"], {
            "name": "local-tei",
            "configured_model": "Qwen/Qwen3-Embedding-0.6B",
        })
        RUNNER.assert_metric_identity(
            [("novelworld_embedding_requests_total", {
                "service": "agent-service", "provider": "local-tei",
                "model": "Qwen/Qwen3-Embedding-0.6B",
            }, 1.0)],
            include_embedding=True,
            expected_embedding_provider="local-tei",
            expected_embedding_model="Qwen/Qwen3-Embedding-0.6B",
        )
        events = self.terminal_runner(journey)

        def prestart():
            self.assertFalse(Path(self.value["ledger_path"]).exists())
            events.append("prestart")

        with mock.patch.object(journey, "prestart_v5", side_effect=prestart):
            self.assertEqual(RUNNER.run_diagnostic(journey), 0)
        self.assertEqual(events, ["prestart", "execute", "terminal", "cleanup"])

        for path in self.output.iterdir():
            path.unlink()
        self.value = self.v5_value()
        self.value["budget_id"] = str(uuid.uuid4())
        self.value["ledger_path"] = str(self.directory / (self.value["budget_id"] + ".jsonl"))
        journey = self.journey()
        prestart_log = self.directory / "prestart-release-adopt.log"
        prestart_log.write_bytes(b"provider API key: test-only\n")
        journey.prestart_release_log = prestart_log
        cleaned = []
        with mock.patch.object(
            journey, "prestart_v5",
            side_effect=RUNNER.diagnostic.DiagnosticFailure(
                "local_embedding_embedding_command_failed_exit_22", exit_code=22),
        ), mock.patch.object(
            journey, "prestart_cleanup_v5", side_effect=lambda: cleaned.append(True)
        ), mock.patch.object(journey, "execute") as execute, mock.patch.object(
            journey, "write_report"
        ) as report:
            self.assertEqual(RUNNER.run_diagnostic(journey), 1)
        self.assertEqual(cleaned, [True])
        evidence = (self.output / "prestart-failure-private.json").read_bytes()
        private = json.loads(evidence)
        self.assertEqual(
            private["primary_failure_code"],
            "local_embedding_embedding_command_failed_exit_22",
        )
        self.assertEqual(private["prestart_release_log"], {
            "byte_count": len(prestart_log.read_bytes()),
            "sha256": CONTROL.digest(prestart_log.read_bytes()),
            "truncated": False,
        })
        self.assertNotIn("test-only", evidence.decode())
        row = json.loads(Path(self.value["ledger_path"]).read_text())
        self.assertEqual(row["schema"], CONTROL.PRESTART_SCHEMA_V2)
        self.assertEqual(row["failure_codes"], [
            "local_embedding_embedding_command_failed_exit_22",
        ])
        self.assertEqual(row["prestart_evidence_file"], "prestart-failure-private.json")
        self.assertEqual(row["prestart_evidence_sha256"], CONTROL.digest(evidence))
        self.assertTrue(row["cleanup_proven"])
        execute.assert_not_called()
        report.assert_not_called()
        with self.assertRaises(CONTROL.DiagnosticFailure):
            self.load()

        for path in self.output.iterdir():
            path.unlink()
        self.value = self.v5_value()
        self.value["budget_id"] = str(uuid.uuid4())
        self.value["ledger_path"] = str(self.directory / (self.value["budget_id"] + ".jsonl"))
        journey = self.journey()
        with mock.patch.object(journey, "prestart_v5"), mock.patch.object(
            journey, "prestart_cleanup_v5"
        ) as cleanup, mock.patch.object(
            CONTROL, "sync_directory", side_effect=OSError("synthetic")
        ):
            self.assertEqual(RUNNER.run_diagnostic(journey), 1)
        cleanup.assert_not_called()
        self.assertTrue(journey.diagnostic_ledger.created)
        self.assertTrue(Path(self.value["ledger_path"]).exists())

    def test_v5_uncertain_prestart_freezes_registration_without_started(self):
        self.value = self.v5_value()
        journey = self.journey()
        journey.inventory_captured = True
        journey.prestart_docker_mutation_unknown = True
        with mock.patch.object(
            journey, "prestart_v5", side_effect=RUNNER.QualificationFailure("interrupted")
        ), mock.patch.object(
            RUNNER.diagnostic, "bounded_command"
        ) as docker:
            self.assertEqual(RUNNER.run_diagnostic(journey), 1)
        docker.assert_not_called()
        row = json.loads(Path(self.value["ledger_path"]).read_text())
        self.assertEqual(row["schema"], CONTROL.PRESTART_SCHEMA_V2)
        self.assertEqual(row["status"], "Frozen")
        self.assertEqual(row["project"], journey.project)
        self.assertEqual(row["failure_codes"], [
            "interrupted", "diagnostic_docker_outcome_unknown",
        ])
        self.assertFalse(row["cleanup_proven"])
        evidence = (self.output / "prestart-failure-private.json").read_bytes()
        self.assertEqual(row["prestart_evidence_sha256"], CONTROL.digest(evidence))
        self.assertNotIn("registration", row)
        with self.assertRaises(CONTROL.DiagnosticFailure):
            self.load()

    def test_v5_prestart_evidence_write_failure_still_freezes(self):
        self.value = self.v5_value()
        journey = self.journey()
        with mock.patch.object(
            journey, "prestart_v5", side_effect=RUNNER.QualificationFailure("probe_failed")
        ), mock.patch.object(
            journey, "persist_prestart_failure", side_effect=OSError("synthetic")
        ), mock.patch.object(journey, "prestart_cleanup_v5"):
            self.assertEqual(RUNNER.run_diagnostic(journey), 1)
        row = json.loads(Path(self.value["ledger_path"]).read_text())
        self.assertEqual(row["failure_codes"], [
            "probe_failed", "diagnostic_prestart_evidence_unproven",
        ])
        self.assertIsNone(row["prestart_evidence_file"])
        self.assertIsNone(row["prestart_evidence_sha256"])
        self.assertTrue(row["cleanup_proven"])
        self.assertNotEqual(row["status"], "Started")
        with self.assertRaises(CONTROL.DiagnosticFailure):
            self.load()

    def test_v5_v6_prestart_proves_keyless_pinned_runtime_and_vector(self):
        cases = []
        for schema, path in ((CONTROL.REGISTRATION_SCHEMA_V5, CONTROL.PROFILE_PATH_V3),
                             (CONTROL.REGISTRATION_SCHEMA_V6, CONTROL.PROFILE_PATH_V4)):
            profile = json.loads((ROOT / path).read_bytes())
            cases.append((schema, path, {"EMBEDDING_IMAGE": profile["embedding_runtime_image"],
                                 "NGINX_IMAGE": profile["embedding_probe_image"]}))
        cases.append((CONTROL.REGISTRATION_SCHEMA_V7, CONTROL.PROFILE_PATH_V4,
                      self.load(self.v7_value()).infrastructure_images))
        for schema, path, images in cases:
            profile = json.loads((ROOT / path).read_bytes())
            journey = object.__new__(RUNNER.Journey)
            journey.local_embedding = True
            journey.project = journey.prefix = "nwq-abcdef1234"
            journey.diagnostic_registration = mock.Mock(
                profile=profile, infrastructure_images=images, value={"schema": schema})
            journey.private_report = {}
            journey.report = {"stages": []}
            journey.current_stage = "preflight"
            journey.base_prestarted = False
            journey.preflight = mock.Mock()
            journey.prepare_compose = mock.Mock()
            journey.adopt_initial_release = mock.Mock()
            journey.compose = mock.Mock()
            tei_id, nginx_id = "sha256:" + "a" * 64, "sha256:" + "b" * 64
            environment = (["RAYON_NUM_THREADS=4", "MKL_NUM_THREADS=4"]
                           if schema == CONTROL.REGISTRATION_SCHEMA_V7 else ["RAYON_NUM_THREADS=8"])
            command = [
                "--model-id", profile["embedding_model"],
                "--revision", profile["embedding_model_revision"],
                "--served-model-name", profile["embedding_model"],
                "--dtype", "float32",
                "--max-batch-tokens", "4096",
                "--max-client-batch-size", "1",
                "--payload-limit", "8192",
                "--json-output",
            ]

            def inspect(kind, name):
                if kind == "container" and name.endswith("-embedding"):
                    return {
                        "Image": tei_id,
                        "Config": {"Image": images["EMBEDDING_IMAGE"], "Cmd": command, "Env": environment,
                                   "Labels": {"com.docker.compose.project": journey.project}},
                        "HostConfig": {"PortBindings": {}},
                        "Mounts": [{"Type": "volume", "Destination": "/data", "Name": "cache"}],
                    }
                if kind == "container":
                    return {"Image": nginx_id, "Config": {
                        "Image": images["NGINX_IMAGE"],
                        "Labels": {"com.docker.compose.project": journey.project},
                    }}
                if kind == "volume":
                    return {"Labels": {"com.docker.compose.project": journey.project}}
                image_id = tei_id if name == images["EMBEDDING_IMAGE"] else nginx_id
                digest = name.split("@", 1)[1]
                return {"Id": image_id, "RepoDigests": ["registry.invalid/image@" + digest]}

            calls = []
            embedding_response = {
                "model": profile["embedding_model"],
                "usage": {"prompt_tokens": 6, "total_tokens": 6},
                "data": [{"embedding": [0.0] * 1024}],
            }
            info_response = {
                "model_id": profile["embedding_model"],
                "model_sha": profile["embedding_model_revision"],
            }
            command_failures = {}
            health_times = []
            now = 0

            def reset():
                nonlocal now
                now = 0
                calls.clear()
                health_times.clear()
                command_failures.clear()
                journey.base_prestarted = False
                journey.private_report = {}
                journey.report["stages"].clear()

            def bounded(command, *, stdin=b"", **_kwargs):
                nonlocal now
                calls.append((command, stdin))
                if command[-1] == "/usr/bin/curl":
                    step = "curl_check"
                elif command[-1].endswith("/health"):
                    step = "health"
                    if health_times:
                        now = health_times.pop(0)
                elif command[-1].endswith("/info"):
                    step = "info"
                elif command[-1].endswith("/v1/embeddings"):
                    step = "embedding"
                else:
                    step = None
                nginx = journey.prefix + "-nginx"
                if step == "curl_check":
                    self.assertEqual(command, ["docker", "exec", nginx, "test", "-x", "/usr/bin/curl"])
                else:
                    expected_prefix = ["docker", "exec", "-i", nginx, "/usr/bin/curl",
                                       "--fail", "--silent", "--show-error", "--max-time", "5"]
                    if step == "embedding":
                        expected_prefix += ["--header", "Content-Type: application/json", "--data-binary", "@-"]
                    endpoint = "/v1/embeddings" if step == "embedding" else f"/{step}"
                    self.assertEqual(command, [*expected_prefix, "http://embedding:80" + endpoint])
                payload = (b'{"input":"NovelWorld local embedding probe","model":"'
                           + profile["embedding_model"].encode() + b'"}')
                self.assertEqual(stdin, payload if step == "embedding" else b"")
                if step in command_failures:
                    failure = command_failures[step]
                    if isinstance(failure, list):
                        failure = failure.pop(0)
                        if not command_failures[step]:
                            del command_failures[step]
                    if failure is not None:
                        raise failure
                if command[-1].endswith("/info"):
                    return (info_response if isinstance(info_response, bytes)
                            else CONTROL.canonical(info_response))
                if command[-1].endswith("/v1/embeddings"):
                    # Docker forwards stdin only when exec is interactive.
                    options = command[2:command.index(journey.prefix + "-nginx")]
                    container_stdin = stdin if "-i" in options else b""
                    self.assertEqual(CONTROL.strict_json(container_stdin), {
                        "input": "NovelWorld local embedding probe",
                        "model": profile["embedding_model"],
                    })
                    self.assertEqual(command[command.index("--data-binary") + 1], "@-")
                    return (embedding_response if isinstance(embedding_response, bytes)
                            else CONTROL.canonical(embedding_response))
                return b""

            @contextmanager
            def probe_commands():
                with mock.patch.object(RUNNER, "docker_inspect", side_effect=inspect), \
                        mock.patch.object(RUNNER.diagnostic, "bounded_command", side_effect=bounded):
                    yield

            with probe_commands():
                journey.prestart_v5()
            self.assertTrue(journey.base_prestarted)
            self.assertEqual(journey.private_report["local_embedding_prestart"]["runtime_image"],
                             images["EMBEDDING_IMAGE"])
            self.assertEqual(journey.private_report["local_embedding_prestart"]["probe_image"],
                             images["NGINX_IMAGE"])
            self.assertEqual(
                journey.private_report["local_embedding_prestart"]["provider_dimensions"], 1024
            )
            self.assertEqual(
                journey.private_report["local_embedding_prestart"]["storage_dimensions"], 1536
            )
            self.assertTrue(all("Authorization" not in command for command, _ in calls))
            self.assertEqual(list(self.output.iterdir()), [])

            if schema == CONTROL.REGISTRATION_SCHEMA_V7:
                rayon, mkl = "RAYON_NUM_THREADS=4", "MKL_NUM_THREADS=4"
                cases = [(invalid, False) for invalid in (None, {}, [7])]
                cases += [
                    ([*left, *right], left == [rayon] and right == [mkl])
                    for left in ([], [rayon], ["RAYON_NUM_THREADS=8"], [rayon, rayon])
                    for right in ([], [mkl], ["MKL_NUM_THREADS=8"], [mkl, mkl])
                ]
                unrelated = ["PATH=/usr/bin", "RAYON_NUM_THREADS_HINT=8", "MKL_NUM_THREADS_HINT=8"]
                cases += [([rayon, mkl, rayon], False), ([mkl, rayon, mkl], False),
                          (["PATH=/usr/bin", mkl, rayon], True)]
                cases += [([*unrelated, *ordering], True)
                          for ordering in ((rayon, mkl), (mkl, rayon))]
                for environment, accepted in cases:
                    with self.subTest(environment=environment), probe_commands():
                        reset()
                        if accepted:
                            journey.prestart_v5()
                            self.assertTrue(journey.base_prestarted)
                        else:
                            with self.assertRaises(RUNNER.QualificationFailure) as invalid:
                                journey.prestart_v5()
                            self.assertEqual(invalid.exception.code, "local_embedding_thread_limits_invalid")
                            self.assertEqual(calls, [])
            else:
                environment = ["RAYON_NUM_THREADS=8", "RAYON_NUM_THREADS=4", "UNRELATED=1"]
                reset()
                with probe_commands():
                    journey.prestart_v5()
                self.assertTrue(journey.base_prestarted)

            for invalid_response in (None, [], "not-an-object"):
                with self.subTest(profile=path, response=invalid_response):
                    reset()
                    embedding_response = invalid_response
                    with probe_commands():
                        with self.assertRaises(RUNNER.QualificationFailure) as invalid:
                            journey.prestart_v5()
                    self.assertEqual(invalid.exception.code, "local_embedding_probe_invalid")

            for step, malformed, expected in (
                ("info", b"{not-json", "local_embedding_model_identity_invalid"),
                ("embedding", b"{not-json", "local_embedding_probe_invalid"),
            ):
                with self.subTest(profile=path, malformed_json=step):
                    reset()
                    if step == "info":
                        info_response = malformed
                    else:
                        embedding_response = malformed
                    with probe_commands():
                        with self.assertRaises(RUNNER.QualificationFailure) as invalid:
                            journey.prestart_v5()
                    self.assertEqual(invalid.exception.code, expected)
                    info_response = {
                        "model_id": profile["embedding_model"],
                        "model_sha": profile["embedding_model_revision"],
                    }
                    embedding_response = {
                        "model": profile["embedding_model"],
                        "usage": {"prompt_tokens": 6, "total_tokens": 6},
                        "data": [{"embedding": [0.0] * 1024}],
                    }

            embedding_response = {
                "model": profile["embedding_model"],
                "usage": {"prompt_tokens": 6, "total_tokens": 6},
                "data": [{"embedding": [0.0] * 1024}],
            }
            def failure(exit_code):
                return RUNNER.diagnostic.DiagnosticFailure(
                    "diagnostic_command_timeout" if exit_code is None else "diagnostic_command_failed",
                    exit_code=exit_code,
                )

            retryable = [failure(code) for code in (6, 7, 22, 28, None)]
            unsafe = RUNNER.diagnostic.DiagnosticFailure("diagnostic_command_failed_unknown")
            # The outcome table has one row on each side of the inclusive deadline.
            histories = [
                ((result.exit_code, observed, prefix), [*early, result, None],
                 [*times, observed, observed + 1], prefix + sleeps, error)
                for result in retryable
                for observed, sleeps, error in ((1199, 1, None),
                                                (1200, 0, "local_embedding_health_timeout"),
                                                (1201, 0, "local_embedding_health_timeout"))
                for prefix, early, times in ((0, [], []), (1, [retryable[0]], [10]))
            ]
            histories.extend((
                ("mixed_success", [*retryable, None], [0, 1, 2, 3, 1199, 1200], 5, None),
                ("unsafe_after_retry", [retryable[0], unsafe], [0, 1201], 1, unsafe.code),
                ("signal_after_retry", [retryable[1], failure(-6)], [0, 1], 1,
                 "local_embedding_health_command_failed_signal_6"),
                ("late_success", [None], [1201], 0, None),
            ))
            histories.extend((code, [RUNNER.diagnostic.DiagnosticFailure(code)], [0], 0, code)
                             for code in ("diagnostic_command_stop_unproven",
                                          "diagnostic_command_output_oversized",
                                          "diagnostic_command_bounds_invalid",
                                          "diagnostic_command_failed_unknown"))
            histories.append(("no_exit_code", [RUNNER.diagnostic.DiagnosticFailure(
                "diagnostic_command_failed")], [0], 0, "local_embedding_health_command_failed"))
            histories.extend((code, [failure(code)], [0], 0, f"local_embedding_health_command_failed_{suffix}")
                             for code, suffix in ((5, "exit_5"), (125, "exit_125"), (-9, "signal_9")))
            for label, results, timestamps, sleeps, error in histories:
                with self.subTest(schema=schema, history=label):
                    reset()
                    command_failures["health"] = results.copy()
                    health_times[:] = timestamps
                    with probe_commands(), \
                            mock.patch.object(RUNNER.time, "monotonic", side_effect=lambda: now), \
                            mock.patch.object(RUNNER.time, "sleep") as sleep:
                        if error is None:
                            journey.prestart_v5()
                        else:
                            with self.assertRaises((RUNNER.QualificationFailure,
                                                    RUNNER.diagnostic.DiagnosticFailure)) as stopped:
                                journey.prestart_v5()
                            self.assertEqual(stopped.exception.code, error)
                            if error != "local_embedding_health_timeout":
                                self.assertEqual(stopped.exception.exit_code, results[-1].exit_code)
                    self.assertEqual(sleep.call_args_list, [mock.call(1)] * sleeps)
                    expected = ["/usr/bin/curl"] + ["http://embedding:80/health"] * (sleeps + 1)
                    if error is None:
                        expected += ["http://embedding:80/info", "http://embedding:80/v1/embeddings"]
                    self.assertEqual([argv[-1] for argv, _ in calls], expected)
                    self.assertEqual(journey.base_prestarted, error is None)
                    self.assertEqual("local_embedding_prestart" in journey.private_report, error is None)

            for step, endpoints in (
                ("curl_check", ["/usr/bin/curl"]),
                ("info", ["/usr/bin/curl", "http://embedding:80/health", "http://embedding:80/info"]),
                ("embedding", ["/usr/bin/curl", "http://embedding:80/health",
                               "http://embedding:80/info", "http://embedding:80/v1/embeddings"]),
            ):
                for error, suffix in ((failure(7), "command_failed_exit_7"),
                                      (failure(22), "command_failed_exit_22"),
                                      (failure(28), "command_failed_exit_28"),
                                      (failure(None), "command_timeout"),
                                      (failure(-22), "command_failed_signal_22"),
                                      (unsafe, None)):
                    with self.subTest(schema=schema, step=step, suffix=suffix):
                        reset()
                        command_failures[step] = error
                        with probe_commands(), \
                                mock.patch.object(RUNNER.time, "monotonic", side_effect=lambda: now), \
                                mock.patch.object(RUNNER.time, "sleep") as sleep:
                            with self.assertRaises(RUNNER.diagnostic.DiagnosticFailure) as stopped:
                                journey.prestart_v5()
                        self.assertEqual(stopped.exception.code,
                                         f"local_embedding_{step}_{suffix}" if suffix else unsafe.code)
                        self.assertEqual(stopped.exception.exit_code, error.exit_code)
                        self.assertEqual([argv[-1] for argv, _ in calls], endpoints)
                        sleep.assert_not_called()
                        self.assertFalse(journey.base_prestarted)

            if schema == CONTROL.REGISTRATION_SCHEMA_V6:
                original = journey
                for step, error, expected in (
                    ("curl_check", failure(7), "local_embedding_curl_check_command_failed_exit_7"),
                    ("health", unsafe, "diagnostic_command_failed_unknown"),
                    ("embedding", failure(None), "local_embedding_embedding_command_timeout"),
                ):
                    with self.subTest(frozen_step=step), tempfile.TemporaryDirectory(
                        dir=self.directory
                    ) as directory:
                        root = Path(directory)
                        output = root / "output"
                        output.mkdir(mode=0o700)
                        with mock.patch.multiple(
                            self, directory=root, output=output, base=root / "base.env",
                            candidate=root / "candidate.env", registration_file=root / "registration.json",
                        ):
                            value = self.v6_value()
                            value.update(output_dir=str(output), budget_id=str(uuid.uuid4()))
                            value["ledger_path"] = str(root / (value["budget_id"] + ".jsonl"))
                            journey = self.journey(value)
                        reset()
                        command_failures[step] = error
                        with mock.patch.multiple(
                            journey, preflight=mock.DEFAULT, prepare_compose=mock.DEFAULT,
                            adopt_initial_release=mock.DEFAULT, compose=mock.DEFAULT,
                            prestart_cleanup_v5=mock.DEFAULT, execute=mock.DEFAULT,
                            write_report=mock.DEFAULT,
                        ) as effects, mock.patch.object(
                            journey.diagnostic_ledger, "start"
                        ) as started, probe_commands(), mock.patch.object(
                            RUNNER.time, "monotonic", side_effect=lambda: now
                        ):
                            self.assertEqual(RUNNER.run_diagnostic(journey), 1)
                        for effect in (started, effects["execute"], effects["write_report"]):
                            effect.assert_not_called()
                        effects["prestart_cleanup_v5"].assert_called_once()
                        row = json.loads(Path(value["ledger_path"]).read_text())
                        self.assertEqual(row["status"], "Frozen")
                        self.assertEqual(row["failure_codes"], [expected])
                        self.assertTrue(row["cleanup_proven"])
                        evidence = output / "prestart-failure-private.json"
                        self.assertEqual(list(output.iterdir()), [evidence])
                        self.assertEqual(row["prestart_evidence_sha256"], CONTROL.digest(evidence.read_bytes()))
                        self.assertEqual(json.loads(evidence.read_bytes())["primary_failure_code"], expected)
                journey = original

    def test_v5_prestart_cleanup_removes_only_labelled_project_resources(self):
        journey = object.__new__(RUNNER.Journey)
        journey.project = journey.prefix = "nwq-abcdef1234"
        journey.inventory_captured = True
        journey.runtime_temp = None
        journey.stack_started = True
        unrelated = {
            "containers": {"other": {"labels": {}}},
            "volumes": {},
            "networks": {},
        }
        labels = {"com.docker.compose.project": journey.project}
        before = copy.deepcopy(unrelated)
        before["containers"][journey.prefix + "-agent-service"] = {
            "id": "a" * 64, "labels": labels,
        }
        before["networks"][journey.project + "_novel-net"] = {
            "id": "b" * 64, "labels": labels,
        }
        before["volumes"][journey.project + "_embedding_model_cache"] = {
            "labels": labels,
        }
        journey.user_stack_before = unrelated
        commands = []

        def bounded(command, **_kwargs):
            commands.append(command)
            return b""

        with mock.patch.object(
            RUNNER, "docker_inventory_snapshot",
            side_effect=[before, unrelated, unrelated, unrelated]
        ), mock.patch.object(
            RUNNER.diagnostic, "bounded_command", side_effect=bounded
        ), mock.patch.object(RUNNER.time, "sleep") as sleep:
            journey.prestart_cleanup_v5()
        self.assertEqual([command[1] for command in commands], ["rm", "network", "volume"])
        self.assertEqual(sleep.call_count, 2)
        self.assertFalse(journey.stack_started)
        self.assertEqual(list(self.output.iterdir()), [])

    def test_terminal_started_precedes_execution_and_passed_follows_durable_reports(self):
        journey = self.journey()
        events = self.terminal_runner(journey)
        original = journey.diagnostic_ledger.finish

        def finish(passed, codes):
            self.assertTrue(passed)
            public = json.loads((self.output / "journey-report.json").read_bytes())
            private = json.loads((self.output / "journey-private.json").read_bytes())
            self.assertEqual(public["outcome"], "completed")
            self.assertEqual(private["runner_report"]["outcome"], "completed")
            events.append("finish")
            original(passed, codes)

        with mock.patch.object(journey.diagnostic_ledger, "finish", side_effect=finish):
            self.assertEqual(RUNNER.run_diagnostic(journey), 0)
        self.assertEqual(events, ["execute", "terminal", "cleanup", "finish"])
        rows = [json.loads(line) for line in Path(self.value["ledger_path"]).read_text().splitlines()]
        self.assertEqual([row["status"] for row in rows], ["Started", "Passed"])

    def test_terminal_repeated_int_term_runs_cleanup_once_and_preserves_original_failure(self):
        journey = self.journey()
        previous = {number: RUNNER.signal.getsignal(number)
                    for number in (RUNNER.signal.SIGINT, RUNNER.signal.SIGTERM)}
        events = []

        def execute():
            journey.diagnostic_failure("original_product_failure")
            RUNNER.signal.getsignal(RUNNER.signal.SIGINT)(RUNNER.signal.SIGINT, None)
            self.fail("cancel must stop product requests")

        def terminal():
            events.append("terminal")
            for number in (RUNNER.signal.SIGINT, RUNNER.signal.SIGTERM):
                RUNNER.signal.getsignal(number)(number, None)

        self.terminal_runner(journey, execute=execute, terminal=terminal)
        self.assertEqual(RUNNER.run_diagnostic(journey), 1)
        self.assertEqual(events, ["terminal"])
        journey.cleanup.assert_called_once()
        self.assertEqual(journey.report["failure"]["code"], "original_product_failure")
        self.assertEqual(journey.diagnostic_failures.count("diagnostic_cancelled"), 1)
        for number, handler in previous.items():
            self.assertEqual(RUNNER.signal.getsignal(number), handler)
        rows = [json.loads(line) for line in Path(self.value["ledger_path"]).read_text().splitlines()]
        self.assertEqual([row["status"] for row in rows], ["Started", "Failed"])

    def test_terminal_evidence_exception_revokes_volume_deletion_before_cleanup(self):
        journey = self.journey()

        def terminal():
            journey.diagnostic_evidence_durable = True
            raise OSError("synthetic-private-detail")

        def cleanup():
            self.assertFalse(journey.diagnostic_evidence_durable)

        self.terminal_runner(journey, terminal=terminal, cleanup=cleanup)
        self.assertEqual(RUNNER.run_diagnostic(journey), 1)
        self.assertNotIn("synthetic-private-detail", (self.output / "journey-report.json").read_text())
        self.assertIn("diagnostic_terminal_unproven", journey.diagnostic_failures)

    def test_final_report_failure_does_not_pass_or_repeat_cleanup(self):
        journey = self.journey()
        self.terminal_runner(journey)
        with mock.patch.object(journey, "write_report", side_effect=OSError("private-path")):
            self.assertEqual(RUNNER.run_diagnostic(journey), 1)
        journey.cleanup.assert_called_once()
        rows = [json.loads(line) for line in Path(self.value["ledger_path"]).read_text().splitlines()]
        self.assertEqual([row["status"] for row in rows], ["Started", "Failed"])
        self.assertEqual(rows[-1]["failure_codes"], ["diagnostic_report_write_failed"])
        self.assertTrue((self.output / "terminal-failure.json").is_file())

    def test_terminal_ledger_failure_never_retries_or_returns_success(self):
        journey = self.journey()
        self.terminal_runner(journey)
        with mock.patch.object(journey.diagnostic_ledger, "finish", side_effect=OSError("fsync")) as finish:
            self.assertEqual(RUNNER.run_diagnostic(journey), 1)
        finish.assert_called_once()
        self.assertIsNone(journey.diagnostic_ledger.descriptor)
        marker = json.loads((self.output / "terminal-failure.json").read_bytes())
        self.assertEqual(marker["outcome"], "failed")
        self.assertIn("diagnostic_terminal_write_failed", marker["failure_codes"])
        public = json.loads((self.output / "journey-report.json").read_bytes())
        private = json.loads((self.output / "journey-private.json").read_bytes())
        self.assertEqual(public["outcome"], "failed")
        self.assertEqual(private["runner_report"]["outcome"], "failed")

    def test_existing_started_refusal_does_not_execute_cleanup_or_write_reports(self):
        journey = self.journey()
        ledger = Path(self.value["ledger_path"])
        ledger.write_bytes(b"partial-started")
        with mock.patch.object(journey, "execute") as execute, mock.patch.object(
            journey, "cleanup"
        ) as cleanup, mock.patch.object(journey, "write_report") as report:
            self.assertEqual(RUNNER.run_diagnostic(journey), 1)
        execute.assert_not_called()
        cleanup.assert_not_called()
        report.assert_not_called()
        self.assertEqual(ledger.read_bytes(), b"partial-started")

    def test_terminal_exact_payers_and_unresolved_drain_bound(self):
        for scenario in ("complete", "missing", "unresolved", "recreated", "image-drift", "metrics-drift",
                         "parser-error", "interrupt", "response-log-error", "response-log-rewrite"):
            with self.subTest(scenario=scenario):
                journey = self.journey()
                journey.cleanup_required = True
                registration, snapshot = self.snapshot(settled=True)
                snapshot["receipts"] = []
                snapshot["budget"].update(sealed=True, charged_attempts=0, charged_tokens=0,
                                          charged_cost_micro_cny=0)
                journey.diagnostic_registration = registration
                journey.diagnostic_last_snapshot = snapshot

                def observability(*_):
                    if scenario in ("parser-error", "interrupt"):
                        raise ValueError("synthetic invalid metrics") if scenario == "parser-error" else KeyboardInterrupt()
                    journey.report["llm_metrics"] = {"counter_totals": [] if scenario != "metrics-drift" else [{
                        "operation": "setup_connection", "provider_model": "deepseek/" + CONTROL.MODEL,
                        "counter": "attempts.success", "value": 1,
                    }]}
                ids = {service: f"{index:064x}" for index, service in enumerate(RUNNER.SERVICE_PORTS, 1)}
                journey.private_report["release_images"] = {"base": {
                    service.upper().replace("-", "_") + "_IMAGE": {
                        "container_id": identifier, "image_id": "sha256:" + "a" * 64,
                        "repository_digest": "registry.invalid/service@sha256:" + "b" * 64,
                    }
                    for service, identifier in ids.items()
                }}
                if scenario in ("recreated", "image-drift"):
                    ids["agent-service"] = "d" * 64
                if scenario == "response-log-error":
                    journey.private_report["observability_finalized"] = True
                    journey.report["journey"]["llm_budget_passed"] = True
                    journey.private_report["response_model_collection_errors"] = {
                        "base": ["user-service:response_model_log_capture_failed"]
                    }

                def bounded(command, **_):
                    if command[1:4] == ["ps", "--all", "--no-trunc"]:
                        return "".join(f"{identifier} {journey.prefix}-{service}\n"
                                       for service, identifier in ids.items()
                                       if scenario != "missing" or service != "agent-service").encode()
                    if command[1] == "inspect":
                        return CONTROL.canonical([{
                            "Id": command[-1], "State": {"Running": False},
                            "Image": "sha256:" + ("e" if scenario == "image-drift" else "a") * 64,
                            "Config": {"Image": "registry.invalid/service@sha256:" + "b" * 64},
                        }])
                    return b""

                aggregate = {"unresolved_attempts": int(scenario == "unresolved"), "sealed": True}
                if scenario == "response-log-rewrite":
                    service = "narrative-service"
                    model = journey.expected_model
                    status = self.directory / "terminal-response-model.prom"
                    status.write_text(
                        'novelworld_llm_requests_total{contract="llm-observability-v1",'
                        f'service="{service}",provider="deepseek",model="{model}",'
                        'operation="narrative_transition",mode="sync",status="success"} 1\n'
                    )
                    journey.metric_windows = {"current": ("current", status)}
                    response_model = model

                    def marker_capture(argv):
                        owner = argv[-1].removeprefix(journey.prefix + "-")
                        if argv[1] == "inspect":
                            return ids[owner]
                        if owner != service:
                            return ""
                        return json.dumps({"fields": {
                            "message": "LLM response model observed", "provider": "deepseek",
                            "configured_model": model, "response_model": response_model,
                            "operation": "narrative_transition", "mode": "sync",
                        }})

                    journey.evidence_command = marker_capture
                    metric_parser = RUNNER.load_metric_parser(ROOT)

                    def observability(generation):
                        with mock.patch.object(journey, "collect_metrics"), mock.patch.object(
                            RUNNER, "summarize_metrics", return_value={"counter_totals": []}
                        ), mock.patch.object(RUNNER, "load_metric_parser", return_value=metric_parser), \
                                mock.patch.object(metric_parser, "verify_many", return_value={"passed": True}):
                            RUNNER.Journey.finalize_observability(journey, generation)

                    observability("candidate-final")
                    self.assertTrue(journey.private_report["observability_finalized"])
                    self.assertTrue(journey.report["journey"]["llm_budget_passed"])
                    response_model = "rewritten-model"

                # Jump over the 300-second drain without real sleeping. Later
                # reads remain inside the independent 30-second stop deadline.
                tick = iter([0, 301, 302, 303])
                with mock.patch.object(journey, "diagnostic_owner_control"), mock.patch.object(
                    journey, "diagnostic_checkpoint", return_value=aggregate
                ), mock.patch.object(journey, "finalize_observability", side_effect=observability), mock.patch.object(
                    RUNNER.diagnostic, "bounded_command", side_effect=bounded
                ) as commands, mock.patch.object(RUNNER, "write_private") as evidence, mock.patch.object(
                    RUNNER.diagnostic, "sync_directory"
                ), mock.patch.object(RUNNER.time, "monotonic", side_effect=lambda: next(tick, 304)):
                    journey.diagnostic_terminal()
                self.assertEqual(journey.diagnostic_evidence_durable, scenario in ("complete", "recreated"))
                if scenario == "response-log-rewrite":
                    self.assertIn("response_model_collection_failed", journey.diagnostic_failures)
                    self.assertTrue(journey.private_report["diagnostic_payers_stopped"])
                    self.assertTrue(journey.private_report["diagnostic_metrics_reconciled"])
                    self.assertTrue(journey.private_report["observability_finalized"])
                    self.assertTrue(journey.report["journey"]["llm_budget_passed"])
                    self.assertEqual(journey.report["provider"]["observed_response_models"], {model: 1})
                if scenario == "response-log-error":
                    self.assertFalse(journey.diagnostic_evidence_durable)
                    self.assertTrue(journey.private_report["diagnostic_payers_stopped"])
                    self.assertTrue(any(call.args[0][1] == "stop" for call in commands.call_args_list))
                if scenario == "missing":
                    self.assertIn("diagnostic_payer_inventory_unproven", journey.diagnostic_failures)
                if scenario == "unresolved":
                    self.assertIn("diagnostic_unresolved_receipts", journey.diagnostic_failures)
                if scenario == "image-drift":
                    self.assertIn("diagnostic_payer_stop_unproven", journey.diagnostic_failures)
                if scenario == "metrics-drift":
                    self.assertIn("diagnostic_metrics_receipt_mismatch", journey.diagnostic_failures)
                if scenario in ("parser-error", "interrupt"):
                    self.assertIn("diagnostic_terminal_evidence_failed", journey.diagnostic_failures)
                    self.assertTrue(journey.private_report["diagnostic_payers_stopped"])
                    self.assertTrue(any(call.args[0][1] == "stop" for call in commands.call_args_list))
                    self.assertTrue(any(call.args[0].name == "pre-cleanup-private.json"
                                        for call in evidence.call_args_list))

    def test_terminal_cancels_release_process_before_seal_and_stops_payers_on_failure(self):
        journey = self.journey()
        journey.cleanup_required = True
        process = mock.Mock(pid=4242)
        events = []

        def wait(**kwargs):
            events.append(("release_wait", kwargs["timeout"]))
            raise subprocess.TimeoutExpired(["release"], kwargs["timeout"])

        process.wait.side_effect = wait
        journey.active_release_process = process
        registration = self.load()
        journey.diagnostic_registration = registration
        journey.diagnostic_last_snapshot = {
            "budget": {**registration.binding, **{
                key: item for key, item in self.value["limits"].items() if key != "profile"},
                "charged_attempts": 0, "charged_tokens": 0,
                "charged_cost_micro_cny": 0, "sealed": True},
            "receipts": [],
        }
        journey.report["llm_metrics"] = {"counter_totals": []}
        journey.private_report["release_images"] = {"base": {
            service.upper().replace("-", "_") + "_IMAGE": {
                "container_id": f"{index:064x}", "image_id": "sha256:" + "a" * 64,
                "repository_digest": "registry.invalid/service@sha256:" + "b" * 64,
            }
            for index, service in enumerate(RUNNER.SERVICE_PORTS, 1)
        }}
        ids = {service: f"{index:064x}" for index, service in enumerate(RUNNER.SERVICE_PORTS, 1)}

        def owner_control(**kwargs):
            if kwargs.get("seal"):
                events.append("seal")

        def bounded(command, **_kwargs):
            if command[1:4] == ["ps", "--all", "--no-trunc"]:
                events.append("payer_inventory")
                return "".join(f"{identifier} {journey.prefix}-{service}\n"
                               for service, identifier in ids.items()).encode()
            if command[1] == "stop":
                events.append("payer_stop")
                return b""
            if command[1:3] == ["ps", "--format"]:
                return b""
            if command[1] == "inspect":
                identifier = command[-1]
                return CONTROL.canonical([{
                    "Id": identifier, "State": {"Running": False},
                    "Image": "sha256:" + "a" * 64,
                    "Config": {"Image": "registry.invalid/service@sha256:" + "b" * 64},
                }])
            return b""

        def observability(*_args):
            journey.report["llm_metrics"] = {"counter_totals": []}

        with mock.patch.object(RUNNER.os, "killpg", side_effect=lambda pid, sig: events.append(("killpg", pid, sig))), \
             mock.patch.object(journey, "diagnostic_owner_control", side_effect=owner_control), \
             mock.patch.object(journey, "diagnostic_checkpoint", return_value={"unresolved_attempts": 0, "sealed": True}), \
             mock.patch.object(journey, "finalize_observability", side_effect=observability), \
             mock.patch.object(RUNNER.diagnostic, "bounded_command", side_effect=bounded):
            journey.diagnostic_terminal()

        self.assertEqual(events[:4], [("killpg", 4242, RUNNER.signal.SIGKILL),
                                      ("release_wait", 10), "seal", "payer_inventory"])
        self.assertIn("payer_stop", events)
        self.assertFalse(journey.diagnostic_evidence_durable)
        self.assertIn("diagnostic_release_stop_unproven", journey.diagnostic_failures)
        self.assertTrue(journey.private_report["diagnostic_payers_stopped"])
        self.assertEqual(journey.diagnostic_failures, ["diagnostic_release_stop_unproven"])
        self.assertTrue((self.output / "pre-cleanup-private.json").is_file())

    def test_source_identity_reads_actual_committed_prompts_and_schema(self):
        sha = RUNNER.git(ROOT, "rev-parse", "HEAD")
        identities = CONTROL.source_identities(ROOT, sha, sha)
        self.assertEqual(identities["base"], identities["candidate"])
        # Current source can differ from the frozen legacy journey defaults.
        self.assertEqual(identities["candidate"]["prompt_versions"], {
            "canon": "canon-chunk-v13+event-grouping-v6", "branch": RUNNER.EXPECTED_BRANCH_PROMPT,
            "world": RUNNER.EXPECTED_WORLD_PROMPT,
        })
        self.assertIn("infra/postgres", identities["base"]["source_trees"])

    def cohort_v2(self):
        identity = {
            "manifest_version": "h4-cohort-v2",
            "prompt_schema_identities": {
                "base": {"prompt_versions": {
                    "canon": RUNNER.EXPECTED_CANON_PROMPT,
                    "branch": RUNNER.EXPECTED_BRANCH_PROMPT, "world": "world-turn-v2"}},
                "candidate": {"prompt_versions": {
                    "canon": "canon-chunk-v11+event-grouping-v5",
                    "branch": "narrative-transition-v2", "world": "world-turn-v3"}},
            },
        }
        return {"manifest_version": "h4-cohort-v2", "identity": identity,
                "cohort_id": RUNNER.sha256_bytes(RUNNER.canonical_json(identity))}

    def prompt_identity_journey(self, versions, *, registered,
                                canon_versions=None, branch_versions=None, decoys=()):
        # Disposable offline SQL stub executes the same aggregate query;
        # FILTER and JSON ->> syntax also work in SQLite, without a provider.
        database = sqlite3.connect(":memory:")
        self.addCleanup(database.close)
        database.executescript("""
            CREATE TABLE canon_story_models (novel_id TEXT, prompt_version TEXT);
            CREATE TABLE user_choices (novel_id TEXT, user_id TEXT, node_id TEXT, transition TEXT);
            CREATE TABLE world_turns (
                novel_id TEXT, status TEXT, expected_turn_number INTEGER, transition TEXT
            );
        """)
        database.executemany("INSERT INTO canon_story_models VALUES (?, ?)", [
            ("novel", version) for version in (
                [RUNNER.EXPECTED_CANON_PROMPT] if canon_versions is None else canon_versions)])
        database.executemany("INSERT INTO user_choices VALUES (?, ?, ?, ?)", [
            ("novel", "user", "node", json.dumps({"prompt_version": version})) for version in (
                [RUNNER.EXPECTED_BRANCH_PROMPT] if branch_versions is None else branch_versions)])
        database.executemany("INSERT INTO world_turns VALUES (?, ?, ?, ?)", [
            ("novel", "completed", number, json.dumps({"prompt_version": version}))
            for number, version in versions
        ])
        database.executemany("INSERT INTO world_turns VALUES (?, ?, ?, ?)", [
            (novel, status, number, json.dumps({"prompt_version": version}))
            for novel, status, number, version in decoys
        ])
        journey = object.__new__(RUNNER.Journey)
        journey.report = {"journey": {}}
        journey.journey_slice = "core"
        journey.cohort_manifest = None
        registration_value = {
            "prompt_schema_identities": {
                "base": {"prompt_versions": {
                    "canon": RUNNER.EXPECTED_CANON_PROMPT,
                    "branch": RUNNER.EXPECTED_BRANCH_PROMPT, "world": "world-turn-v2"}},
                "candidate": {"prompt_versions": {
                    "canon": "canon-chunk-v12+event-grouping-v5",
                    "branch": "narrative-transition-v3", "world": "world-turn-v3"}},
            },
        }
        journey.diagnostic_registration = (
            mock.Mock(value=registration_value) if registered else None)
        journey.db_scalar = lambda query: database.execute(query).fetchone()[0]
        return journey, registration_value

    def test_cohort_v2_manifest_hashes_its_schema_and_preserves_v1(self):
        path = self.directory / "cohort.json"
        v1 = {"manifest_version": "h4-cohort-v1", "identity": {"registered": True}}
        v1["cohort_id"] = RUNNER.sha256_bytes(RUNNER.canonical_json(v1["identity"]))
        for value in (v1, self.cohort_v2()):
            path.write_text(json.dumps(value))
            self.assertEqual(RUNNER.load_cohort_manifest(path), value)
        invalid = self.cohort_v2()
        del invalid["identity"]["manifest_version"]
        invalid["cohort_id"] = RUNNER.sha256_bytes(RUNNER.canonical_json(invalid["identity"]))
        for value in (invalid, {**self.cohort_v2(), "manifest_version": "h4-cohort-v3"},
                      {**self.cohort_v2(), "cohort_id": v1["cohort_id"]}):
            path.write_text(json.dumps(value))
            with self.assertRaises(RUNNER.QualificationFailure):
                RUNNER.load_cohort_manifest(path)

    def test_cohort_v2_checks_base_core_and_candidate_legacy_prompts(self):
        rows = [(number, "world-turn-v2" if number < 6 else "world-turn-v3")
                for number in range(12)]
        cohort = self.cohort_v2()
        frozen = CONTROL.canonical(cohort)
        for journey_slice, release in (("core", "base"), ("legacy-character", "candidate")):
            with self.subTest(slice=journey_slice):
                expected = cohort["identity"]["prompt_schema_identities"][release]["prompt_versions"]
                journey, _ = self.prompt_identity_journey(
                    rows, registered=False, canon_versions=[expected["canon"]],
                    branch_versions=[expected["branch"]])
                journey.cohort_manifest = cohort
                journey.journey_slice = journey_slice
                with mock.patch.object(RUNNER.diagnostic, "source_identities") as identities:
                    journey.verify_prompt_identity("novel", include_world=journey_slice == "core")
                identities.assert_not_called()
                observed = journey.report["journey"]["prompt_identity"]
                self.assertEqual(observed["canon"], expected["canon"])
                self.assertEqual(observed["branch"], expected["branch"])
        self.assertEqual(CONTROL.canonical(cohort), frozen)

    def test_cohort_v2_rejects_wrong_release_empty_and_mixed_facts(self):
        core = self.cohort_v2()["identity"]["prompt_schema_identities"]["base"]["prompt_versions"]
        candidate = self.cohort_v2()["identity"]["prompt_schema_identities"]["candidate"]["prompt_versions"]
        for journey_slice, canon, branch in (
            ("core", [candidate["canon"]], [core["branch"]]),
            ("legacy-character", [core["canon"]], [candidate["branch"]]),
            ("legacy-character", [candidate["canon"]], [core["branch"]]),
            ("core", [], [core["branch"]]), ("core", [core["canon"]], []),
            ("core", [core["canon"], candidate["canon"]], [core["branch"]]),
            ("core", [core["canon"]], [core["branch"], candidate["branch"]]),
        ):
            with self.subTest(slice=journey_slice, canon=canon, branch=branch):
                journey, _ = self.prompt_identity_journey(
                    [], registered=False, canon_versions=canon, branch_versions=branch)
                journey.cohort_manifest = self.cohort_v2()
                journey.journey_slice = journey_slice
                with self.assertRaises(RUNNER.QualificationFailure) as rejected:
                    journey.verify_prompt_identity("novel", include_world=False)
                self.assertEqual(rejected.exception.code, "prompt_identity_mismatch")

    def test_cohort_v2_rejects_missing_malformed_and_injected_versions(self):
        for metadata in ({}, {"base": None}, {"base": {"prompt_versions": []}}):
            journey, _ = self.prompt_identity_journey([], registered=False)
            journey.cohort_manifest = self.cohort_v2()
            journey.cohort_manifest["identity"]["prompt_schema_identities"] = metadata
            with self.assertRaises(RUNNER.QualificationFailure):
                journey.source_prompt_versions("base")
        for name in ("canon", "branch", "world"):
            for malformed in (None, "", "x" * 101, "v1' OR '1'='1"):
                journey, _ = self.prompt_identity_journey([], registered=False)
                journey.cohort_manifest = self.cohort_v2()
                versions = journey.cohort_manifest["identity"]["prompt_schema_identities"]["base"]["prompt_versions"]
                versions[name] = malformed
                with self.subTest(name=name, value=malformed), self.assertRaises(RUNNER.QualificationFailure):
                    journey.source_prompt_versions("base")

    def test_legacy_branch_response_and_persisted_version_use_candidate(self):
        candidate = "narrative-transition-v2"
        frozen = RUNNER.EXPECTED_BRANCH_PROMPT
        for v2, response, persisted, valid in (
            (True, candidate, candidate, True),
            (True, frozen, candidate, False), (True, candidate, frozen, False),
            (False, frozen, frozen, True), (False, candidate, frozen, False),
        ):
            with self.subTest(v2=v2, response=response, persisted=persisted):
                journey, _ = self.prompt_identity_journey(
                    [], registered=False, branch_versions=[persisted])
                journey.cohort_manifest = self.cohort_v2() if v2 else None
                choice = {"transition": {"prompt_version": response}}
                if valid:
                    journey.verify_compatibility_branch_prompt(choice, "user", "node")
                else:
                    with self.assertRaises(RUNNER.QualificationFailure) as rejected:
                        journey.verify_compatibility_branch_prompt(choice, "user", "node")
                    self.assertEqual(rejected.exception.code, "compatibility_branch_prompt_identity_mismatch")

    def test_registered_world_prompts_follow_bound_base_and_candidate_stages(self):
        rows = [(number, "world-turn-v2" if number < 6 else "world-turn-v3")
                for number in range(12)]
        journey, registration = self.prompt_identity_journey(rows, registered=True)
        frozen = CONTROL.canonical(registration)
        with mock.patch.object(RUNNER.diagnostic, "source_identities") as identities:
            journey.verify_prompt_identity("novel", include_world=True)
        identities.assert_not_called()
        self.assertEqual(CONTROL.canonical(registration), frozen)
        self.assertEqual(journey.report["journey"]["prompt_identity"]["world"],
                         {"base": "world-turn-v2", "candidate": "world-turn-v3"})

    def test_registered_canon_and_branch_use_bound_baseline_versions(self):
        rows = [(number, "world-turn-v2" if number < 6 else "world-turn-v3")
                for number in range(12)]
        canon = "canon-chunk-v11+event-grouping-v5"
        branch = "narrative-transition-v2"
        journey, registration = self.prompt_identity_journey(
            rows, registered=True, canon_versions=[canon], branch_versions=[branch])
        registration["prompt_schema_identities"]["base"]["prompt_versions"].update(
            canon=canon, branch=branch)
        frozen = CONTROL.canonical(registration)
        with mock.patch.object(RUNNER.diagnostic, "source_identities") as identities:
            journey.verify_prompt_identity("novel", include_world=True)
        identities.assert_not_called()
        self.assertEqual(CONTROL.canonical(registration), frozen)
        self.assertEqual(journey.report["journey"]["prompt_identity"], {
            "canon": canon, "branch": branch,
            "world": {"base": "world-turn-v2", "candidate": "world-turn-v3"},
        })

    def test_registered_canon_and_branch_reject_wrong_empty_and_mixed_facts(self):
        canon = "canon-chunk-v11+event-grouping-v5"
        branch = "narrative-transition-v2"
        candidate_canon = "canon-chunk-v12+event-grouping-v5"
        candidate_branch = "narrative-transition-v3"
        for canon_rows, branch_rows in (
            ([RUNNER.EXPECTED_CANON_PROMPT], [RUNNER.EXPECTED_BRANCH_PROMPT]),
            ([RUNNER.EXPECTED_CANON_PROMPT], [branch]),
            ([canon], [RUNNER.EXPECTED_BRANCH_PROMPT]),
            ([candidate_canon], [branch]), ([canon], [candidate_branch]),
            ([], [branch]), ([canon], []),
            ([canon, candidate_canon], [branch]), ([canon], [branch, candidate_branch]),
        ):
            with self.subTest(canon=canon_rows, branch=branch_rows):
                journey, registration = self.prompt_identity_journey(
                    [], registered=True, canon_versions=canon_rows, branch_versions=branch_rows)
                registration["prompt_schema_identities"]["base"]["prompt_versions"].update(
                    canon=canon, branch=branch)
                with self.assertRaises(RUNNER.QualificationFailure) as rejected:
                    journey.verify_prompt_identity("novel", include_world=False)
                self.assertEqual(rejected.exception.code, "prompt_identity_mismatch")

    def test_registered_prompts_reject_missing_malformed_and_injected_versions(self):
        for metadata in ({}, {"base": None}, {"base": {"prompt_versions": []}}):
            journey, registration = self.prompt_identity_journey([], registered=True)
            registration["prompt_schema_identities"] = metadata
            with self.assertRaises(RUNNER.QualificationFailure):
                journey.source_prompt_versions("base")
        for release in ("base", "candidate"):
            for name in ("canon", "branch", "world"):
                for malformed in (None, "", "x" * 101, "v1' OR '1'='1"):
                    journey, registration = self.prompt_identity_journey([], registered=True)
                    registration["prompt_schema_identities"][release]["prompt_versions"][name] = malformed
                    with self.subTest(release=release, name=name, value=malformed), \
                         self.assertRaises(RUNNER.QualificationFailure):
                        journey.source_prompt_versions(release)

    def test_registered_world_prompts_reject_swapped_unknown_and_wrong_stage_rows(self):
        valid = [(number, "world-turn-v2" if number < 6 else "world-turn-v3")
                 for number in range(12)]
        cases = {
            "swapped": [(number, "world-turn-v3" if number < 6 else "world-turn-v2")
                        for number in range(12)],
            "base_wrong": [(0, "world-turn-v3"), *valid[1:]],
            "candidate_wrong": [*valid[:6], (6, "world-turn-v2"), *valid[7:]],
            "unknown": [*valid[:11], (11, "world-turn-v99")],
            "missing": valid[:-1],
            "duplicate": [*valid[:11], valid[10]],
            "outside_stage": [*valid[:11], (12, "world-turn-v3")],
        }
        self.assertEqual(valid[5:7], [(5, "world-turn-v2"), (6, "world-turn-v3")])
        cases.update(extra=[*valid, valid[0]], before_window=[(-1, valid[0][1]), *valid[1:]])
        for index, (_, version) in enumerate(valid):
            other = "world-turn-v3" if version == "world-turn-v2" else "world-turn-v2"
            same_stage = valid[(index + 1) % 6 + (6 if index >= 6 else 0)]
            for label, row in (("other", (index, other)), ("unknown", (index, "world-turn-v99")),
                               ("null", (index, None)), ("repeated", same_stage)):
                cases[f"{index}-{label}"] = [*valid[:index], row, *valid[index + 1:]]

        decoys = [("novel", "failed", 6, "world-turn-v2"),
                  ("another-novel", "completed", 5, "world-turn-v3")]
        for registered in (True, False):
            for label, rows in {**cases, "ordered": valid, "reversed": valid[::-1],
                                "interleaved": valid[::2] + valid[1::2]}.items():
                with self.subTest(label=label, registered_diagnostic=registered):
                    journey, registration = self.prompt_identity_journey(
                        rows, registered=registered, decoys=decoys)
                    if not registered:
                        journey.cohort_manifest = self.cohort_v2()
                    identity = (registration if registered else journey.cohort_manifest["identity"])
                    stages = identity["prompt_schema_identities"]
                    base = stages["base"]["prompt_versions"]
                    candidate = stages["candidate"]["prompt_versions"]
                    for key in ("canon", "branch"):
                        self.assertNotEqual(base[key], candidate[key])
                    if label in ("ordered", "reversed", "interleaved"):
                        journey.verify_prompt_identity("novel", include_world=True)
                        self.assertEqual(journey.report["journey"]["prompt_identity"], {
                            "canon": base["canon"], "branch": base["branch"],
                            "world": {"base": "world-turn-v2", "candidate": "world-turn-v3"},
                        })
                    else:
                        with self.assertRaises(RUNNER.QualificationFailure) as rejected:
                            journey.verify_prompt_identity("novel", include_world=True)
                        self.assertEqual(rejected.exception.code, "prompt_identity_mismatch")
                        self.assertNotIn("prompt_identity", journey.report["journey"])

            for base_world, candidate_world in (("world-turn-v17", "world-turn-v23"),
                                                ("world-turn-v17", "world-turn-v17")):
                with self.subTest(registered_diagnostic=registered, base=base_world,
                                  candidate=candidate_world):
                    rows = [(number, base_world if number < 6 else candidate_world)
                            for number in range(12)]
                    journey, identity = self.prompt_identity_journey(
                        rows, registered=registered, decoys=decoys)
                    if not registered:
                        journey.cohort_manifest = self.cohort_v2()
                        identity = journey.cohort_manifest["identity"]
                    stages = identity["prompt_schema_identities"]
                    stages["base"]["prompt_versions"]["world"] = base_world
                    stages["candidate"]["prompt_versions"]["world"] = candidate_world
                    if not registered:
                        journey.cohort_manifest["cohort_id"] = RUNNER.sha256_bytes(
                            RUNNER.canonical_json(identity))
                    journey.verify_prompt_identity("novel", include_world=True)
                    self.assertEqual(journey.report["journey"]["prompt_identity"], {
                        "canon": stages["base"]["prompt_versions"]["canon"],
                        "branch": stages["base"]["prompt_versions"]["branch"],
                        "world": {"base": base_world, "candidate": candidate_world},
                    })

    def test_registered_world_prompts_require_valid_registration_metadata(self):
        rows = [(number, "world-turn-v3") for number in range(12)]
        for malformed in [{}, {"base": None}, {
            "base": {"prompt_versions": {"world": "world-turn-v2"}},
            "candidate": {"prompt_versions": {"world": "world-turn-v3' OR '1'='1"}},
        }]:
            with self.subTest(metadata=malformed):
                journey, registration = self.prompt_identity_journey(rows, registered=True)
                registration["prompt_schema_identities"] = malformed
                with self.assertRaises(RUNNER.QualificationFailure) as rejected:
                    journey.verify_prompt_identity("novel", include_world=True)
                self.assertEqual(rejected.exception.code, "prompt_identity_mismatch")

    def test_unregistered_world_prompts_still_require_current_version_for_every_row(self):
        current = [(number, RUNNER.EXPECTED_WORLD_PROMPT) for number in range(12)]
        journey, _ = self.prompt_identity_journey(current, registered=False)
        journey.verify_prompt_identity("novel", include_world=True)
        self.assertEqual(journey.report["journey"]["prompt_identity"]["world"],
                         RUNNER.EXPECTED_WORLD_PROMPT)
        mixed = [(0, "world-turn-v2"), *current[1:]]
        journey, _ = self.prompt_identity_journey(mixed, registered=False)
        with self.assertRaises(RUNNER.QualificationFailure) as rejected:
            journey.verify_prompt_identity("novel", include_world=True)
        self.assertEqual(rejected.exception.code, "prompt_identity_mismatch")

    def test_artifact_preflight_rejects_metadata_only_changes_and_wrong_identity(self):
        journey = self.journey()
        registration = journey.diagnostic_registration
        mode = "valid"

        def command(argv, **_):
            if argv[0] == "git":
                if "diff" in argv:
                    return b"docs/ROADMAP.md\0" if mode == "tooling-only" else b"services/agent-service/src/main.rs\0"
                return b""
            self.assertEqual(argv[:3], ["docker", "image", "inspect"])
            reference = argv[-1]
            label = "base" if reference.endswith("b" * 64) else "candidate"
            image_id = next(iter(registration.value[label + "_application_image_ids"].values()))
            layers = ["sha256:" + ("c" if label == "base" or mode == "metadata-only" else "d") * 64]
            return CONTROL.canonical([{
                "Id": "sha256:" + "0" * 64 if mode == "wrong-id" else image_id,
                "RepoDigests": [reference], "RootFS": {"Layers": layers},
            }])

        with mock.patch.object(CONTROL, "bounded_command", side_effect=command):
            CONTROL.verify_artifacts(registration, ROOT, journey.base_manifest, journey.candidate_manifest)
            for mode in ("metadata-only", "wrong-id", "tooling-only"):
                with self.subTest(mode=mode), self.assertRaises(CONTROL.DiagnosticFailure):
                    CONTROL.verify_artifacts(registration, ROOT, journey.base_manifest, journey.candidate_manifest)

    def test_build_input_mapping_and_real_git_path_boundaries(self):
        rust = CONTROL.APP_KEYS - {"FRONTEND_IMAGE"}
        for path, expected in (
            ("Cargo.lock", rust), ("Cargo.toml", rust),
            ("infra/docker/Dockerfile.rust-service", rust), (".dockerignore", rust),
            ("crates/llm-client/src/lib.rs", rust),
            ("services/agent-service/Cargo.toml", {"AGENT_SERVICE_IMAGE"}),
            ("services/novel-service/build.rs", {"NOVEL_SERVICE_IMAGE"}),
            ("gateway/src/main.rs", {"GATEWAY_IMAGE"}),
            (CONTROL.PROFILE_PATH.as_posix(), rust - {"GATEWAY_IMAGE"}),
            *(("frontend/" + name, {"FRONTEND_IMAGE"}) for name in (
                "package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml", "Dockerfile",
                ".dockerignore", "vite.config.ts", "postcss.config.js", "tsconfig.json",
                "tsconfig.node.json", "index.html", "nginx-spa.conf", "public/icon.svg",
            )),
            ("docs/ROADMAP.md", set()), ("tests/e2e/diagnostic_journey.py", set()),
            ("tools/h1-eval/policy-v2.json", set()),
            ("crates/llm-client/README.md", set()),
            ("crates/llm-client/examples/diagnostic_budget_driver.rs", set()),
            ("frontend/eslint.config.js", set()),
        ):
            with self.subTest(path=path):
                self.assertEqual(CONTROL.affected_application_images([path]), expected)

        repo = self.directory / "git-history"
        repo.mkdir()

        def git(*args):
            return CONTROL.bounded_command(["git", "-C", str(repo), *args])

        git("init", "-q")
        git("config", "user.name", "Offline Test")
        git("config", "user.email", "test@example.invalid")
        (repo / "frontend").mkdir()
        package = repo / "frontend/package.json"
        package.write_text("{}\n")
        git("add", ".")
        git("-c", "commit.gpgsign=false", "commit", "-qm", "base")
        package.write_text('{"private":true}\n')
        (repo / "docs").mkdir()
        (repo / "docs/newline\nfrontend.txt").write_text("not an application input\n")

        def changed_images():
            paths = git("diff", "--no-renames", "--name-only", "-z", "HEAD", "--")
            return CONTROL.affected_application_images([
                CONTROL.os.fsdecode(path) for path in paths.split(b"\0") if path
            ])

        git("add", ".")
        self.assertEqual(changed_images(), {"FRONTEND_IMAGE"})
        git("-c", "commit.gpgsign=false", "commit", "-qm", "dependency input")
        package.rename(repo / "docs/moved-package.json")
        git("add", "-A")
        self.assertEqual(changed_images(), {"FRONTEND_IMAGE"})
        git("-c", "commit.gpgsign=false", "commit", "-qm", "remove application input")
        (repo / "docs/newline\nfrontend.txt").write_text("docs only\n")
        self.assertEqual(changed_images(), set())

    def test_build_input_requires_corresponding_image_content_change(self):
        journey = self.journey()
        registration = journey.diagnostic_registration
        for manifest in (journey.base_manifest, journey.candidate_manifest):
            for key in CONTROL.APP_KEYS:
                manifest[key] = manifest[key].replace("@sha256:", "/" + key.lower() + "@sha256:")

        case = {"paths": b"", "changed_image": None}

        def command(argv, **_):
            if argv[0] == "git":
                return case["paths"] if "diff" in argv else b""
            reference = argv[-1]
            label = "base" if reference.endswith("b" * 64) else "candidate"
            manifest = journey.base_manifest if label == "base" else journey.candidate_manifest
            key = next(key for key in CONTROL.APP_KEYS if manifest[key] == reference)
            changed = label == "candidate" and key == case["changed_image"]
            return CONTROL.canonical([{
                "Id": registration.value[label + "_application_image_ids"][key],
                "RepoDigests": [reference],
                "RootFS": {"Layers": ["sha256:" + ("d" if changed else "c") * 64]},
            }])

        with mock.patch.object(CONTROL, "bounded_command", side_effect=command):
            cases = (
                ("frontend inputs and image change", b"frontend/pnpm-lock.yaml\0",
                 "FRONTEND_IMAGE", True),
                ("frontend inputs but unrelated image changes", b"frontend/pnpm-lock.yaml\0",
                 "GATEWAY_IMAGE", False),
                ("frontend inputs but layers stay unchanged", b"frontend/pnpm-lock.yaml\0",
                 None, False),
                ("Rust-only input change with unchanged frontend",
                 b"services/novel-service/src/domain/services/character_extractor.rs\0",
                 "NOVEL_SERVICE_IMAGE", True),
                ("Rust-only input with unrelated frontend image change",
                 b"services/novel-service/src/domain/services/character_extractor.rs\0",
                 "FRONTEND_IMAGE", False),
            )
            for name, paths, changed_image, should_pass in cases:
                with self.subTest(case=name):
                    case.update(paths=paths, changed_image=changed_image)
                    if should_pass:
                        CONTROL.verify_artifacts(
                            registration, ROOT, journey.base_manifest, journey.candidate_manifest
                        )
                    else:
                        with self.assertRaises(CONTROL.DiagnosticFailure):
                            CONTROL.verify_artifacts(
                                registration, ROOT, journey.base_manifest, journey.candidate_manifest
                            )

    def test_diagnostic_cli_refuses_mixed_modes_before_config_or_execution(self):
        for arguments in (
            ["--diagnostic-registration", "/private/registration.json"],
            ["--diagnostic-registration-sha256", "a" * 64],
            ["--evidence-class", "Qualification"],
            ["--slice", "legacy-character"],
            ["--ledger", "/private/qualification-ledger.json"],
        ):
            if len(arguments) == 2 and arguments[0] not in (
                "--diagnostic-registration", "--diagnostic-registration-sha256"
            ):
                arguments += ["--diagnostic-registration", "/private/registration.json",
                              "--diagnostic-registration-sha256", "a" * 64]
            with mock.patch.object(sys, "argv", ["runner", *arguments]), mock.patch.object(
                RUNNER, "load_config"
            ) as config, self.assertRaises(RUNNER.QualificationFailure):
                RUNNER.main()
                config.assert_not_called()

    def test_diagnostic_cli_validates_registration_source_and_artifacts_before_start(self):
        journey = self.journey()
        registration = journey.diagnostic_registration
        candidate_values = dict(journey.candidate_manifest)
        for key in RUNNER.INFRASTRUCTURE_IMAGE_KEYS:
            candidate_values[key] = journey.base_manifest[key]
        self.candidate.write_text(
            "".join(f"{key}={value}\n" for key, value in candidate_values.items())
        )
        sha = "a" * 40
        arguments = [
            "runner", "--config", str(self.directory / "config.json"),
            "--output-dir", str(self.output), "--git-sha", sha,
            "--base-manifest", str(self.base), "--candidate-manifest", str(self.candidate),
            "--diagnostic-registration", str(self.registration_file),
            "--diagnostic-registration-sha256", registration.sha256,
        ]

        def fake_git(_root, *parts):
            if parts[:2] == ("rev-parse", "HEAD"):
                return sha
            if parts[:2] == ("status", "--porcelain=v1"):
                return ""
            return ""

        for failure, loader, source, artifacts in (
            ("registration", mock.DEFAULT,
             mock.DEFAULT, mock.DEFAULT),
            ("source", registration,
             RUNNER.diagnostic.DiagnosticFailure("synthetic_source_failure"), mock.DEFAULT),
            ("artifacts", registration, {},
             RUNNER.diagnostic.DiagnosticFailure("synthetic_artifact_failure")),
        ):
            with self.subTest(failure=failure), mock.patch.object(sys, "argv", arguments), \
                 mock.patch.object(RUNNER, "git", side_effect=fake_git), \
                 mock.patch.object(RUNNER, "load_config") as config, \
                 mock.patch.object(RUNNER, "Journey") as journey_type, \
                 mock.patch.object(RUNNER.diagnostic, "load_registration") as load_registration, \
                 mock.patch.object(RUNNER.diagnostic, "source_identities") as identities, \
                 mock.patch.object(RUNNER.diagnostic, "verify_artifacts") as verify:
                if failure == "registration":
                    load_registration.side_effect = RUNNER.diagnostic.DiagnosticFailure(
                        "synthetic_registration_failure"
                    )
                    identities.return_value = {}
                elif failure == "source":
                    load_registration.return_value = loader
                    identities.side_effect = source
                else:
                    load_registration.return_value = loader
                    identities.return_value = source
                    verify.side_effect = artifacts
                with self.assertRaises(RUNNER.diagnostic.DiagnosticFailure):
                    RUNNER.main()
                config.assert_not_called()
                journey_type.assert_not_called()

    def test_diagnostic_cli_valid_path_reaches_run_diagnostic_after_artifact_checks(self):
        journey = self.journey()
        registration = journey.diagnostic_registration
        candidate_values = dict(journey.candidate_manifest)
        for key in RUNNER.INFRASTRUCTURE_IMAGE_KEYS:
            candidate_values[key] = journey.base_manifest[key]
        self.candidate.write_text(
            "".join(f"{key}={value}\n" for key, value in candidate_values.items())
        )
        sha = "a" * 40
        arguments = [
            "runner", "--config", str(self.directory / "config.json"),
            "--output-dir", str(self.output), "--git-sha", sha,
            "--base-manifest", str(self.base), "--candidate-manifest", str(self.candidate),
            "--diagnostic-registration", str(self.registration_file),
            "--diagnostic-registration-sha256", registration.sha256,
        ]

        def fake_git(_root, *parts):
            if parts[:2] == ("rev-parse", "HEAD"):
                return sha
            if parts[:2] == ("status", "--porcelain=v1"):
                return ""
            return ""

        fake_journey = mock.Mock(diagnostic_ledger=object())
        with mock.patch.object(sys, "argv", arguments), \
             mock.patch.object(RUNNER, "git", side_effect=fake_git), \
             mock.patch.object(RUNNER.diagnostic, "source_identities", return_value={}), \
             mock.patch.object(RUNNER.diagnostic, "load_registration", return_value=registration), \
             mock.patch.object(RUNNER.diagnostic, "verify_artifacts"), \
             mock.patch.object(RUNNER, "Journey", return_value=fake_journey) as journey_type, \
             mock.patch.object(RUNNER, "run_diagnostic", return_value=0) as run_diagnostic:
            self.assertEqual(RUNNER.main(), 0)
        journey_type.assert_called_once()
        run_diagnostic.assert_called_once_with(fake_journey)

    def test_v6_cli_checks_probe_pins_before_artifacts_config_and_started(self):
        for value in (self.v6_value(), self.v7_value()):
            self.check_cli_infrastructure_pins(value)

    def check_cli_infrastructure_pins(self, value):
        self.value = value
        journey = self.journey()
        registration = journey.diagnostic_registration
        base, candidate = dict(journey.base_manifest), dict(journey.candidate_manifest)
        for key in RUNNER.INFRASTRUCTURE_IMAGE_KEYS:
            candidate[key] = base[key]
        base["NGINX_IMAGE"] = candidate["NGINX_IMAGE"] = registration.infrastructure_images["NGINX_IMAGE"]
        arguments = [
            "runner", "--config", str(journey.config_path),
            "--output-dir", str(self.output), "--git-sha", "a" * 40,
            "--base-manifest", str(self.base), "--candidate-manifest", str(self.candidate),
            "--diagnostic-registration", str(self.registration_file),
            "--diagnostic-registration-sha256", registration.sha256,
        ]

        def fake_git(_root, *parts):
            return "a" * 40 if parts[:2] == ("rev-parse", "HEAD") else ""

        keys = ("POSTGRES_IMAGE", "NGINX_IMAGE") if value["schema"] == CONTROL.REGISTRATION_SCHEMA_V7 else ("NGINX_IMAGE",)
        for wrong_key, wrong in ((key, label) for key in keys for label in ("base", "candidate", None)):
            with self.subTest(schema=value["schema"], wrong=wrong, key=wrong_key):
                for label, path, manifest in (("base", self.base, base), ("candidate", self.candidate, candidate)):
                    manifest_value = dict(manifest)
                    if label == wrong:
                        manifest_value[wrong_key] = "registry.invalid/wrong@sha256:" + "f" * 64
                    path.write_text("".join(f"{key}={item}\n" for key, item in manifest_value.items()))
                fake_journey = mock.Mock(diagnostic_ledger=object())
                with mock.patch.object(sys, "argv", arguments), \
                        mock.patch.object(RUNNER, "git", side_effect=fake_git), \
                        mock.patch.object(RUNNER.diagnostic, "source_identities", return_value={}), \
                        mock.patch.object(RUNNER.diagnostic, "load_registration", return_value=registration), \
                        mock.patch.object(RUNNER.diagnostic, "verify_artifacts") as artifacts, \
                        mock.patch.object(RUNNER, "load_product_input", wraps=RUNNER.load_product_input) as fixture, \
                        mock.patch.object(RUNNER, "load_config") as config, \
                        mock.patch.object(RUNNER, "Journey", return_value=fake_journey) as journey_type, \
                        mock.patch.object(RUNNER, "run_diagnostic", return_value=0) as run_diagnostic, \
                        mock.patch.object(CONTROL.DiagnosticLedger, "start") as started:
                    if wrong:
                        v7 = registration.value["schema"] == CONTROL.REGISTRATION_SCHEMA_V7
                        with self.assertRaises(RUNNER.diagnostic.DiagnosticFailure if v7 else RUNNER.QualificationFailure) as failure:
                            RUNNER.main()
                        self.assertEqual(str(failure.exception), "diagnostic_infrastructure_manifest_mismatch"
                                         if v7 else "embedding_probe_image_mismatch")
                        artifacts.assert_not_called()
                        fixture.assert_not_called()
                        journey_type.assert_not_called()
                        run_diagnostic.assert_not_called()
                    else:
                        self.assertEqual(RUNNER.main(), 0)
                        artifacts.assert_called_once()
                        fixture.assert_called_once_with(ROOT / CONTROL.product_fixture(registration.value["schema"]), prospective=True)
                        self.assertIs(journey_type.call_args.kwargs["diagnostic_registration"], registration)
                        run_diagnostic.assert_called_once_with(fake_journey)
                    config.assert_not_called()
                    started.assert_not_called()

    def test_artifact_verification_rejects_non_ancestor_and_missing_repo_digest(self):
        journey = self.journey()
        registration = journey.diagnostic_registration
        base, candidate = journey.base_manifest, journey.candidate_manifest
        with mock.patch.object(
            CONTROL, "bounded_command",
            side_effect=CONTROL.DiagnosticFailure("synthetic_non_ancestor"),
        ) as command:
            with self.assertRaises(CONTROL.DiagnosticFailure):
                CONTROL.verify_artifacts(registration, ROOT, base, candidate)
            self.assertEqual(command.call_args.args[0][:3], ["git", "-C", str(ROOT)])

        def no_digest(argv, **_kwargs):
            if argv[0] == "git":
                return b"services/agent-service/src/main.rs\0" if "diff" in argv else b""
            return CONTROL.canonical([{
                "Id": registration.value["base_application_image_ids"]["GATEWAY_IMAGE"],
                "RepoDigests": [], "RootFS": {"Layers": ["sha256:" + "c" * 64]},
            }])

        with mock.patch.object(CONTROL, "bounded_command", side_effect=no_digest):
            with self.assertRaises(CONTROL.DiagnosticFailure) as rejected:
                CONTROL.verify_artifacts(registration, ROOT, base, candidate)
        self.assertEqual(rejected.exception.code, "diagnostic_artifact_identity_mismatch")

    def test_capability_probe_failure_in_any_version_or_payer_blocks_adoption(self):
        for failed_index in range(8):
            with self.subTest(failed_index=failed_index):
                journey = self.journey()
                journey.diagnostic_ledger.descriptor = object()
                probes = mock.Mock()
                calls = 0

                def probe(*_args):
                    nonlocal calls
                    calls += 1
                    if calls - 1 == failed_index:
                        # Real helper validation/context/serializer, with only Docker I/O mocked.
                        with mock.patch.object(BUDGET, "bounded_output", side_effect=[
                            b"b" * 64, b"arbitrary-private-child-text", b""]), \
                             mock.patch.object(BUDGET.subprocess, "run") as cleanup:
                            cleanup.return_value.returncode = 0
                            BUDGET.probe("registry/service@sha256:" + "a" * 64,
                                         journey.project, {})

                probes.side_effect = probe
                spec = mock.Mock()
                adapter = mock.Mock(probe=probes, probe_evidence=BUDGET.probe_evidence)
                with mock.patch.object(RUNNER, "docker_inventory_snapshot", return_value={
                    "containers": {}, "volumes": {}, "networks": {}
                }), mock.patch.object(
                    RUNNER, "run", side_effect=lambda command, **_: (
                        "fixture|linux|amd64" if command[:2] == ["docker", "version"]
                        else "fixture-compose" if command[:4] == ["docker", "compose", "version", "--short"]
                        else ""
                    )
                ), mock.patch.object(
                    journey, "validate_release_inputs"
                ), mock.patch.object(
                    journey, "release"
                ) as release, mock.patch.object(
                    RUNNER.importlib.util, "spec_from_file_location", return_value=spec
                ), mock.patch.object(
                    RUNNER.importlib.util, "module_from_spec", return_value=adapter
                ):
                    spec.loader.exec_module = mock.Mock()
                    with self.assertRaises(RUNNER.QualificationFailure) as rejected:
                        journey.preflight()
                self.assertEqual(rejected.exception.code, "diagnostic_artifact_capability_unproven")
                self.assertEqual(probes.call_count, failed_index + 1)
                release.assert_not_called()
                evidence = journey.private_report["diagnostic_probe_evidence"][0]
                self.assertEqual(evidence["primary"]["reason"], "invalid_capability")
                self.assertEqual(evidence["container_id"], "b" * 64)
                self.assertTrue(evidence["name"].startswith(journey.project + "-budget-probe-"))
                private = json.dumps(evidence, allow_nan=False)
                public = json.dumps(journey.public_report(), allow_nan=False)
                self.assertNotIn("arbitrary-private-child-text", private)
                for sensitive in ("diagnostic_probe_evidence", evidence["name"],
                                  evidence["container_id"], "arbitrary-private-child-text"):
                    self.assertNotIn(sensitive, public)

    def test_batched_inventory_runner_preserves_projection_and_rejects_bad_batches(self):
        project = "nwq-abcdef1234"
        container_names = [f"{project}-service-{index:02d}" for index in range(33)]
        volume_names = [f"{project}-volume-{index}" for index in range(2)]
        network_names = ["--network", "network with space", "网络"]
        calls = []

        def runner(command):
            calls.append(command)
            if command[:4] == ["docker", "ps", "-a", "--format"]:
                return "\n".join(reversed(container_names))
            if command[:4] == ["docker", "volume", "ls", "--format"]:
                return "\n".join(reversed(volume_names))
            if command[:4] == ["docker", "network", "ls", "--format"]:
                return "\n".join(reversed(network_names))
            kind = command[1]
            names = command[command.index("--") + 1:]
            values = []
            for name in names:
                if kind == "container":
                    labels = {"com.docker.compose.project": project} if name.endswith("00") else {}
                    values.append({
                        "Id": "a" * 64, "Name": "/" + name, "Image": "sha256:" + "b" * 64,
                        "State": {"Status": "running", "StartedAt": "now"}, "RestartCount": 2,
                        "Config": {"Image": "service@sha256:" + "c" * 64, "Labels": labels},
                        "HostConfig": {"RestartPolicy": {"Name": "unless-stopped"}},
                        "NetworkSettings": {"Networks": {"z-net": {}, "a-net": {}}},
                    })
                elif kind == "volume":
                    values.append({"Name": name, "Driver": "local", "Labels": {
                        "com.docker.compose.project": project}, "Options": {}, "Scope": "local"})
                else:
                    values.append({"Name": name, "Id": "d" * 64, "Driver": "bridge",
                                   "Scope": "local", "Internal": True, "Attachable": False,
                                   "Ingress": False, "IPAM": {},
                                   "Labels": {"com.docker.compose.project": project},
                                   "Containers": {"e" * 64: {"Name": "/owner", "EndpointID": "f" * 64}}})
            return "\n".join(json.dumps(value) for value in values)

        snapshot = RUNNER.docker_inventory_snapshot(runner=runner)
        self.assertEqual(list(snapshot["containers"]), sorted(container_names))
        self.assertEqual(snapshot["containers"][container_names[0]]["networks"], ["a-net", "z-net"])
        self.assertEqual(snapshot["containers"][container_names[0]]["labels"], {
            "com.docker.compose.project": project
        })
        self.assertEqual(snapshot["networks"][network_names[0]]["containers"], {
            "e" * 64: {"name": "/owner", "endpoint_id": "f" * 64}
        })
        self.assertEqual(
            RUNNER.attempt_resources(snapshot, project, project),
            sorted(
                ["containers:" + name for name in container_names]
                + ["networks:" + name for name in network_names]
                + ["volumes:" + name for name in volume_names]
            ),
        )
        inspect_commands = [command for command in calls if "inspect" in command]
        self.assertEqual(len(inspect_commands), 4)
        self.assertTrue(all("Config.Env" not in command for command in inspect_commands))
        self.assertTrue(all("--format" in command for command in inspect_commands))
        self.assertTrue(all(command[command.index("--")] == "--" for command in inspect_commands))
        self.assertEqual(len([command for command in inspect_commands if command[1] == "container"]), 2)

        def invalid_runner(command):
            if command[:4] == ["docker", "ps", "-a", "--format"]:
                return "\n".join(container_names)
            if command[1] == "container":
                names = command[command.index("--") + 1:]
                return json.dumps({"Name": "/wrong"}) + "\n" * len(names)
            return ""

        with self.assertRaises(RUNNER.QualificationFailure) as incomplete:
            RUNNER.docker_inventory_snapshot(runner=invalid_runner)
        self.assertIn(incomplete.exception.code, {"docker_inventory_incomplete", "docker_inspect_invalid"})

        def reordered_runner(command):
            if command[:4] == ["docker", "ps", "-a", "--format"]:
                return "\n".join(container_names)
            if command[1] == "container":
                names = command[command.index("--") + 1:]
                return "\n".join(json.dumps({"Name": "/" + name}) for name in reversed(names))
            return ""

        with self.assertRaises(RUNNER.QualificationFailure) as reordered:
            RUNNER.docker_inventory_snapshot(runner=reordered_runner)
        self.assertEqual(reordered.exception.code, "docker_inventory_incomplete")

    def test_control_seal_rejects_integer_boolean_and_still_cannot_retry(self):
        journey = self.journey()
        journey.internal_service_token = "synthetic-internal-control-value"
        response = {"binding": journey.diagnostic_registration.binding, "sealed": 1}
        with mock.patch.object(RUNNER.diagnostic, "bounded_command", return_value=CONTROL.canonical(response)) as invoke:
            for _ in range(2):
                with self.assertRaises(RUNNER.QualificationFailure):
                    journey.diagnostic_owner_control(seal=True)
            self.assertEqual(invoke.call_count, 1)

    def test_cleanup_without_required_ownership_never_invokes_docker(self):
        journey = self.journey()
        journey.inventory_captured = True
        journey.cleanup_required = False
        with mock.patch.object(RUNNER, "docker_inventory_snapshot") as inventory, mock.patch.object(
            RUNNER.diagnostic, "bounded_command"
        ) as command:
            journey.diagnostic_cleanup()
        inventory.assert_not_called()
        command.assert_not_called()

    def test_cleanup_without_durable_evidence_preserves_volume_but_removes_owned_runtime(self):
        journey = self.journey()
        journey.inventory_captured = True
        journey.cleanup_required = True
        journey.diagnostic_evidence_durable = False
        project = journey.project
        container_id = "a" * 64
        foreign_id = "c" * 64
        foreign_name = project + "-foreign"
        before = {
            "containers": {
                project + "-agent-service": {
                    "id": container_id,
                    "labels": {"com.docker.compose.project": project},
                },
                foreign_name: {
                    "id": foreign_id,
                    "labels": {"com.docker.compose.project": "other-project"},
                }
            },
            "volumes": {
                project + "-postgres": {
                    "labels": {"com.docker.compose.project": project}
                }
            },
            "networks": {
                project + "-default": {
                    "id": "b" * 64,
                    "labels": {"com.docker.compose.project": project},
                }
            },
        }
        after = {"containers": {foreign_name: before["containers"][foreign_name]},
                 "volumes": before["volumes"], "networks": {}}
        with mock.patch.object(
            RUNNER, "docker_inventory_snapshot", side_effect=[before, after]
        ), mock.patch.object(
            RUNNER.diagnostic, "bounded_command", return_value=b""
        ) as command:
            journey.diagnostic_cleanup()
        commands = [call.args[0] for call in command.call_args_list]
        self.assertIn(["docker", "rm", "--force", "--volumes", container_id], commands)
        self.assertNotIn(["docker", "rm", "--force", "--volumes", foreign_id], commands)
        self.assertIn(["docker", "network", "rm", "b" * 64], commands)
        self.assertNotIn(["docker", "volume", "rm", project + "-postgres"], commands)
        self.assertEqual(journey.report["environment"]["isolated_cleanup_completed"], False)
        self.assertIn("diagnostic_cleanup_residue", journey.diagnostic_failures)

    def test_terminal_seal_failure_stops_payers_without_drain_or_retry(self):
        journey = self.journey()
        journey.inventory_captured = True
        journey.cleanup_required = True
        journey.active_release_process = None
        ps_output = f"{'c' * 64} {journey.project}-user-service\n".encode()

        def bounded(command, **_kwargs):
            if command[1:4] == ["ps", "--all", "--no-trunc"]:
                return ps_output
            return b""

        aggregate = {"charged": {"attempts": 0, "tokens": 0, "cost_micro_cny": 0},
                     "unresolved_attempts": 0, "sealed": True}
        with mock.patch.object(
            journey, "diagnostic_owner_control",
            side_effect=RUNNER.QualificationFailure("synthetic_seal_failure"),
        ) as seal, mock.patch.object(
            journey, "diagnostic_checkpoint", return_value=aggregate
        ), mock.patch.object(
            RUNNER.diagnostic, "bounded_command", side_effect=bounded
        ) as command, mock.patch.object(RUNNER.time, "sleep") as sleep:
            journey.diagnostic_terminal()
            journey.diagnostic_terminal()
        seal.assert_called_once_with(seal=True)
        sleep.assert_not_called()
        commands = [call.args[0] for call in command.call_args_list]
        self.assertIn(["docker", "stop", "--time", "0", "c" * 64], commands)
        self.assertTrue(journey.diagnostic_evidence_durable is False)

    def test_v2_registered_subnet_shape_and_presecret_refusal(self):
        value = copy.deepcopy(self.value)
        with self.assertRaises(CONTROL.DiagnosticFailure):
            self.load({**value, "network_subnet": None})  # V1 exact shape.
        value.update(schema=CONTROL.REGISTRATION_SCHEMA_V2, network_subnet=None,
                     product_fixture_sha256=CONTROL.digest((ROOT / CONTROL.product_fixture(
                         CONTROL.REGISTRATION_SCHEMA_V2)).read_bytes()))
        self.load(value)
        for selected in (True, "", "10.2.3.1/28", " 10.2.3.0/28", "10.2.3.0/24",
                         "8.8.8.0/28", "127.0.0.0/28", "2001:db8::/28", "10.02.3.0/28"):
            with self.subTest(subnet=selected), self.assertRaises(CONTROL.DiagnosticFailure):
                self.load({**value, "network_subnet": selected})
        for mutation in ({key: val for key, val in value.items() if key != "network_subnet"},
                         {**value, "overlay_path": "/arbitrary"}):
            with self.assertRaises(CONTROL.DiagnosticFailure): self.load(mutation)
        approved = CONTROL.digest(CONTROL.canonical(value))
        value["network_subnet"] = "10.2.3.0/28"
        with self.assertRaises(CONTROL.DiagnosticFailure): self.load(value, approved)
        registration = self.load(value)
        with mock.patch.object(RUNNER, "load_release_manifest", return_value={}), \
                mock.patch.object(RUNNER, "load_config") as config, \
                mock.patch.object(RUNNER.diagnostic.network, "preflight",
                                  side_effect=CONTROL.network.NetworkFailure("overlap")), \
                mock.patch.object(CONTROL.DiagnosticLedger, "start") as started:
            with self.assertRaises(CONTROL.network.NetworkFailure):
                RUNNER.Journey(ROOT, self.directory / "config", self.output, "a" * 40,
                               self.base, self.candidate, None, None, "bash", "Diagnostic", "core",
                               diagnostic_registration=registration)
            config.assert_not_called()
            started.assert_not_called()
        self.assertNotIn("RELEASE_QUALIFICATION_SUBNET", RUNNER.qualification_environment(
            ROOT, {"RELEASE_QUALIFICATION_SUBNET": "10.9.9.0/28"}))

    def network_fixture(self):
        project, selected = "nwq-abcdef1234", "10.2.3.0/28"
        item = {"Id": "a" * 64, "Name": project + "_novel-net", "Driver": "bridge", "Scope": "local",
                "Internal": False, "EnableIPv6": False, "Options": {},
                "Labels": {"com.docker.compose.project": project, "com.docker.compose.network": "novel-net"},
                "IPAM": {"Config": [{"Subnet": selected, "Gateway": "10.2.3.1"}]}}
        return project, selected, item

    def test_network_topology_all_tables_and_local_engine_fail_closed(self):
        network = CONTROL.network
        _, selected, item = self.network_fixture()
        network.topology(selected, [], [{"dst": "default", "table": "main"}])
        for route in ({"dst": "10.2.3.1", "table": "local"},
                      {"dst": "10.2.0.0/16", "table": 100}, {"dst": "bad"}, {}):
            with self.assertRaises(network.NetworkFailure): network.topology(selected, [], [route])
        with self.assertRaises(network.NetworkFailure): network.topology(selected, [item], [])
        for malformed in ({}, {"IPAM": {}}, {"IPAM": {"Config": [{}]}}):
            with self.assertRaises(network.NetworkFailure): network.topology(selected, [malformed], [])
        engine = {"os": "linux", "name": os.uname().nodename, "kernel": os.uname().release,
                  "distribution": "Linux", "security": []}
        outputs = [b'[{"Name":"default","Endpoints":{"docker":{"Host":"unix:///var/run/docker.sock"}}}]',
                   json.dumps(engine).encode(), b"", b'[{"dst":"default"}]']
        with mock.patch.dict(os.environ, {}, clear=True), \
                mock.patch.object(network, "read_command", side_effect=outputs) as command:
            with self.assertRaises(network.NetworkFailure): network.inventory()  # no local bridge proof
            self.assertFalse(any(call.args[0][:3] == ["docker", "network", "inspect"]
                                 for call in command.call_args_list))
            self.assertEqual(command.call_args.args[0], ["ip", "-j", "-4", "route", "show", "table", "all"])
        for host in ("ssh://elsewhere", "tcp://127.0.0.1:2375"):
            with mock.patch.dict(os.environ, {"DOCKER_HOST": host}, clear=True), \
                    mock.patch.object(network, "read_command", return_value=outputs[0]):
                with self.assertRaises(network.NetworkFailure): network.inventory()
        for bad in (b"{}", b"[", b'[{"Endpoints":{}}]', b'[{"x":1,"x":2}]'):
            with mock.patch.dict(os.environ, {}, clear=True), \
                    mock.patch.object(network, "read_command", return_value=bad):
                with self.assertRaises(network.NetworkFailure): network.inventory()
        bridge = {"Id": "c" * 64, "Name": "bridge", "Driver": "bridge", "Scope": "local",
                  "Options": {"com.docker.network.bridge.name": "docker0"},
                  "IPAM": {"Config": [{"Subnet": "172.17.0.0/16", "Gateway": "172.17.0.1"}]}}
        route = {"dev": "docker0", "dst": "172.17.0.0/16", "prefsrc": "172.17.0.1"}
        valid = [outputs[0], outputs[1], b"c" * 64, json.dumps([bridge]).encode(), json.dumps([route]).encode()]
        with mock.patch.dict(os.environ, {}, clear=True), mock.patch.object(network, "read_command", side_effect=valid):
            self.assertEqual(network.inventory(), ([bridge], [route]))
        for changed in ({**engine, "name": "other-host"}, {**engine, "kernel": "other-kernel"},
                        {**engine, "distribution": "Docker Desktop"}, {**engine, "security": ["name=rootless"]}):
            with mock.patch.dict(os.environ, {}, clear=True), \
                    mock.patch.object(network, "read_command", side_effect=[outputs[0], json.dumps(changed).encode()]):
                with self.assertRaises(network.NetworkFailure): network.inventory()
        for changed in ({**route, "dev": "other"}, {**route, "prefsrc": "172.17.0.2"},
                        {**route, "dst": "172.18.0.0/16"}):
            with mock.patch.dict(os.environ, {}, clear=True), \
                    mock.patch.object(network, "read_command", side_effect=valid[:-1] + [json.dumps([changed]).encode()]):
                with self.assertRaises(network.NetworkFailure): network.inventory()
        with mock.patch.object(network.subprocess, "run", side_effect=subprocess.TimeoutExpired("docker", 5)):
            with self.assertRaises(network.NetworkFailure): network.inventory()

    def test_network_overlay_and_one_creation_identity_across_generations(self):
        network = CONTROL.network
        project, selected, item = self.network_fixture()
        state = self.directory / "network-state"
        state.mkdir(mode=0o700)
        path = Path(network.guard("overlay", selected, state, project, ROOT))
        self.assertEqual(path.read_bytes(), network.overlay_bytes(selected))
        self.assertEqual(path.stat().st_mode & 0o777, 0o600)
        with mock.patch.object(network, "inventory", return_value=([], [])):
            network.guard("check", selected, state, project, ROOT)
            network.guard("before", selected, state, project, ROOT)
            with self.assertRaises(network.NetworkFailure): network.guard("before", selected, state, project, ROOT)
        own_routes = [{"dst": selected, "dev": "br-" + item["Id"][:12]},
                      {"dst": "10.2.3.1", "table": "local", "dev": "br-" + item["Id"][:12]}]
        with mock.patch.object(network, "inventory", return_value=([item], own_routes)):
            network.guard("after", selected, state, project, ROOT)
            for action in ("check", "before", "after", "before", "after"):
                network.guard(action, selected, state, project, ROOT)
        for mutation in ([], [{**item, "Id": "b" * 64}], [{**item, "Labels": {}}],
                         [{**item, "IPAM": {"Config": [{"Subnet": "10.2.4.0/28"}]}}]):
            with mock.patch.object(network, "inventory", return_value=(mutation, [])):
                with self.assertRaises(network.NetworkFailure): network.guard("before", selected, state, project, ROOT)
        with mock.patch.object(network, "inventory", return_value=([item], own_routes + [{"dst": selected, "dev": "other"}])):
            with self.assertRaises(network.NetworkFailure): network.guard("check", selected, state, project, ROOT)
        path.write_bytes(b"networks: changed")
        with self.assertRaises(network.NetworkFailure): network.guard("overlay", selected, state, project, ROOT)
        path.unlink()
        path.symlink_to(self.base)
        with self.assertRaises(network.NetworkFailure): network.guard("overlay", selected, state, project, ROOT)
        fresh = self.directory / "network-fresh"
        fresh.mkdir(mode=0o700)
        with mock.patch.object(network, "inventory", return_value=([item], own_routes)):
            with self.assertRaises(network.NetworkFailure): network.guard("check", selected, fresh, project, ROOT)

    def test_network_guard_accepts_registration_bound_v5_project(self):
        network = CONTROL.network
        project = "nwq-" + "a" * 32
        state = self.directory / "v5-network-state"
        state.mkdir(mode=0o700)
        path = Path(network.guard("overlay", "10.2.3.0/28", state, project, ROOT))
        self.assertEqual(path, state / "qualification-network.yml")

    def test_journey_fixed_network_overlay_and_null_original_compose_argv(self):
        journey = self.journey()
        journey.runtime_root = self.directory / "repo"
        journey.release_state = self.directory / "network-state"
        journey.release_state.mkdir(mode=0o700)
        journey.release_tool = self.directory / "release.sh"
        journey.compose_env = {"RELEASE_QUALIFICATION_SUBNET": ""}
        for selected in (None, "10.2.3.0/28"):
            journey.network_subnet = selected
            with mock.patch.object(RUNNER, "run", return_value="") as run, \
                    mock.patch.object(RUNNER.diagnostic.network, "inventory", return_value=([], [])):
                journey.compose("config", "--quiet")
            argv = run.call_args.args[0]
            files = [argv[index + 1] for index, value in enumerate(argv) if value == "-f"]
            self.assertEqual(files, [str(journey.runtime_root / "docker-compose.yml")] +
                             ([str(journey.release_state / "qualification-network.yml")] if selected else []))

    def test_release_network_guard_propagates_inside_conditional_callers(self):
        source = (ROOT / "infra/docker/release.sh").read_text()
        function = source[source.index("compose() (\n"):source.index("\nrequire_empty_qualification_project()")]
        bin_dir = self.directory / "bin"
        bin_dir.mkdir()
        docker = bin_dir / "docker"
        docker.write_text('#!/bin/sh\nprintf "mutation\\n" >> "$TRACE"\n')
        docker.chmod(0o700)
        for failure in ("overlay", "before", "after", "embedding"):
            trace = self.directory / (failure + ".trace")
            script = """set -euo pipefail
cache_mode=postgres; cache_redis_password=; cache_redis_url=memory://
diagnostic_enabled=$DIAGNOSTIC_ENABLED; qualification_scope=true; qualification_subnet=10.2.3.0/28
container_prefix=nwq-abcdef1234; http_bind=127.0.0.1; http_port=18080
repo_root=/synthetic; secrets_file=/synthetic/env; active_manifest=/synthetic/manifest
compose_project_args=(); compose_deadline_args=(); compose_profile_args=(); network_overlay_args=()
die() { return 1; }
diagnostic() { return 23; }
network_guard() {
  if [[ "$1" == "$FAILURE" ]]; then return 23; fi
  if [[ "$1" == overlay ]]; then printf '%s\n' /private/qualification-network.yml; fi
}
""" + function + "\nif ! compose run --rm --no-deps user-service; then exit 0; else exit 9; fi\n"
            result = subprocess.run(["bash", "-c", script], capture_output=True, timeout=5,
                env={**os.environ, "PATH": str(bin_dir) + os.pathsep + os.environ["PATH"],
                     "TRACE": str(trace), "FAILURE": failure,
                     "DIAGNOSTIC_ENABLED": "true" if failure == "embedding" else "false"})
            self.assertEqual(result.returncode, 0, failure)
            self.assertEqual(trace.exists(), failure == "after")
            if trace.exists(): self.assertEqual(trace.read_text().splitlines(), ["mutation"])
            if failure == "embedding":
                stopping = script[:script.index("\nif ! compose run")] + "\ncompose stop --timeout 5 embedding\n"
                result = subprocess.run(["bash", "-c", stopping], capture_output=True, timeout=5,
                    env={**os.environ, "PATH": str(bin_dir) + os.pathsep + os.environ["PATH"],
                         "TRACE": str(trace), "FAILURE": failure, "DIAGNOSTIC_ENABLED": "true",
                         "diagnostic_id": "synthetic", "diagnostic_limits": "synthetic",
                         "diagnostic_profile": "synthetic"})
                self.assertEqual(result.returncode, 0)
                self.assertEqual(trace.read_text().splitlines(), ["mutation"])

    def test_v2_v3_fixture_selection_and_current_profile_identity(self):
        self.assertEqual(CONTROL.digest((ROOT / "tests/e2e/fixtures/h4-journey-v1.json").read_bytes()),
                         "e01d35e1bdad197876aefce1ae32f43dc93be185f9987c247ef2525c8ed0f9a9")
        self.assertEqual(CONTROL.digest((ROOT / CONTROL.PROFILE_PATH).read_bytes()),
                         "a589b4cb0e4968f5624f8d4039c262ab330ecd5f9524204b39cfa868c8257839")
        value = copy.deepcopy(self.value)
        value["schema"] = CONTROL.REGISTRATION_SCHEMA_V2
        value["network_subnet"] = None
        path = ROOT / CONTROL.product_fixture(value["schema"])
        value["product_fixture_sha256"] = CONTROL.digest(path.read_bytes())
        registration = self.load(value)
        fixture = RUNNER.load_product_input(path, prospective=True)
        old = RUNNER.load_product_input(ROOT / CONTROL.product_fixture(CONTROL.REGISTRATION_SCHEMA))
        self.assertEqual(len(fixture["post_adoption_chats"]), 5)
        for key in old.keys() - {"manifest_version", "case_id"}:
            self.assertEqual(fixture[key], old[key])
        self.assertEqual(registration.binding["profile_sha256"], self.value["profile_sha256"])
        v3 = {**value, "schema": CONTROL.REGISTRATION_SCHEMA_V3}
        self.assertEqual(self.load(v3).value["schema"], CONTROL.REGISTRATION_SCHEMA_V3)
        for schema, digest in [("vision-journey-registration-v4", value["product_fixture_sha256"]),
                               (CONTROL.REGISTRATION_SCHEMA_V2, self.value["product_fixture_sha256"])]:
            invalid = {**value, "schema": schema, "product_fixture_sha256": digest}
            with self.assertRaises(CONTROL.DiagnosticFailure):
                self.load(invalid)

    def test_v2_malformed_fixture_and_slice_reject_before_config(self):
        value = {**self.value, "schema": CONTROL.REGISTRATION_SCHEMA_V2}
        registration = CONTROL.Registration(CONTROL.canonical(value), self.profile)
        fixture = json.loads((ROOT / CONTROL.product_fixture(value["schema"])).read_bytes())
        path = ROOT / CONTROL.product_fixture(value["schema"])
        original_read = Path.read_text
        for mutation in ("missing", "sixth", "version", "case", "v1"):
            invalid = copy.deepcopy(fixture)
            if mutation == "missing": invalid.pop("post_adoption_chats")
            elif mutation == "sixth": invalid["post_adoption_chats"].append("extra")
            elif mutation == "version": invalid["manifest_version"] = "h4-product-input-v1"
            elif mutation == "case": invalid["case_id"] = "zh-self-world"
            else: invalid = json.loads((ROOT / "tests/e2e/fixtures/h4-journey-v1.json").read_bytes())
            def read(selected, *args, **kwargs):
                return json.dumps(invalid) if selected == path else original_read(selected, *args, **kwargs)
            with self.subTest(mutation=mutation), mock.patch.object(Path, "read_text", read), \
                    mock.patch.object(RUNNER, "load_release_manifest", return_value={}), \
                    mock.patch.object(RUNNER, "load_config") as config, \
                    mock.patch.object(RUNNER, "request_bytes") as provider:
                with self.assertRaises(RUNNER.QualificationFailure):
                    RUNNER.Journey(ROOT, self.directory / "config", self.output, "a" * 40,
                                   self.base, self.candidate, None, None, "bash", "Diagnostic",
                                   diagnostic_registration=registration)
                config.assert_not_called()
                provider.assert_not_called()
        for evidence, slice_name, cohort in [("Qualification", "core", None),
                                             ("Diagnostic", "legacy-character", None),
                                             ("Diagnostic", "core", self.directory / "cohort")]:
            with mock.patch.object(RUNNER, "load_release_manifest", return_value={}), \
                    mock.patch.object(RUNNER, "load_cohort_manifest", return_value={}), \
                    mock.patch.object(RUNNER, "load_config") as config:
                with self.assertRaises(RUNNER.QualificationFailure):
                    RUNNER.Journey(ROOT, self.directory / "config", self.output, "a" * 40,
                                   self.base, self.candidate, cohort, self.directory / "ledger" if cohort else None,
                                   "bash", evidence, slice_name, diagnostic_registration=registration)
                config.assert_not_called()

    def summary_fixture(self, enrolled_base=False):
        # These are projected snapshot DTOs, not raw chat_messages table rows.
        scope = {key: str(uuid.uuid4()) for key in ("user_id", "novel_id", "character_id")}
        legacy, candidate = ([str(uuid.uuid4()) for _ in range(count)] for count in (7, 11))
        turns, messages = [], []
        memory_id = str(uuid.uuid4())
        for index, turn_id in enumerate(legacy + candidate):
            sequence = index + 1 if enrolled_base else (index - 6 if index >= 7 else None)
            row = {**scope, **CONTROL.SUMMARY_DEFAULTS, "id": turn_id, "status": "completed",
                   "reader_identity_type": "self", "reader_character_id": None,
                   "reader_identity": "reader", "chapter_context": 4,
                   "persona_source_chapter_high_water": 4, "summary_sequence": sequence}
            if sequence == 10:
                row.update(summary_state="saved", summary_memory_id=memory_id, summary_claim_attempt=2)
            turns.append(row)
            for role in ("user", "character"):
                messages.append({**scope, "id": str(uuid.uuid4()), "turn_id": turn_id, "role": role,
                                 "content": f"source {index} {role}", "reader_identity": "reader",
                                 "chapter_context": 4, "persona_source_chapter_high_water": 4})
        memory = {**scope, "id": memory_id, "layer": "mid", "importance": 6, "embedding": None,
                  "content": "bounded summary", "chapter_number": 4, "persona_source_chapter_high_water": 4}
        anchor_count = 3 if enrolled_base else 10
        def snapshot(count=anchor_count, state="saved"):
            ids = set(legacy + candidate[:count])
            result = {"turns": [copy.deepcopy(row) for row in turns if row["id"] in ids],
                      "messages": [copy.deepcopy(row) for row in messages if row["turn_id"] in ids],
                      "mid": [copy.deepcopy(memory)] if count >= anchor_count and state == "saved" else []}
            if count >= anchor_count:
                anchor = next(row for row in result["turns"] if row["summary_sequence"] == 10)
                anchor["summary_state"] = state
                if state == "pending": anchor["summary_next_attempt_at"] = "2030-01-01T00:00:00Z"
                if state in ("failed", "unknown"): anchor["summary_failure_code"] = "dispatch_unknown"
            return result
        return scope, legacy, candidate, snapshot

    def test_v3_existing_epoch_window_and_immediate_binding(self):
        scope, legacy, candidate, snapshot = self.summary_fixture(enrolled_base=True)
        self.assertIsNone(CONTROL.summary_window(
            snapshot(2), legacy, candidate[:2], scope, enrolled_base=True))
        saved = CONTROL.summary_window(
            snapshot(3), legacy, candidate[:3], scope, enrolled_base=True)
        self.assertEqual(saved["source_turn_ids"], legacy + candidate[:3])
        self.assertEqual(len(saved["source_messages"]), 20)

        journey = object.__new__(RUNNER.Journey)
        journey.summary_base_enrolled = True
        journey.summary_legacy_ids, journey.summary_candidate_ids = legacy, candidate[:3]
        journey.summary_binding, journey.summary_claim_attempt = None, 0
        self.assertIsNone(journey.validate_summary_window(snapshot(3, "pending"), **scope))
        binding = journey.summary_binding
        self.assertEqual(binding[0], candidate[2])
        self.assertEqual(journey.validate_summary_window(snapshot(3), **scope), saved)
        self.assertEqual(journey.summary_binding, binding)

        for state in ("failed", "unknown"):
            with self.assertRaisesRegex(CONTROL.DiagnosticFailure, "summary_window_terminal"):
                CONTROL.summary_window(snapshot(3, state), legacy, candidate[:3], scope,
                                       enrolled_base=True)
        for mutation in ("base_gap", "base_bool", "base_float", "candidate_gap",
                         "second_anchor", "binding_drift"):
            data = snapshot(4)
            if mutation == "base_gap": data["turns"][0]["summary_sequence"] = 2
            elif mutation == "base_bool": data["turns"][0]["summary_sequence"] = True
            elif mutation == "base_float": data["turns"][1]["summary_sequence"] = 2.0
            elif mutation == "candidate_gap": data["turns"][7]["summary_sequence"] = 9
            elif mutation == "second_anchor": data["turns"][10].update(
                summary_state="saved", summary_memory_id=str(uuid.uuid4()), summary_claim_attempt=1)
            else:
                anchor = next(row for row in data["turns"] if row["summary_sequence"] == 10)
                anchor["summary_memory_id"] = str(uuid.uuid4())
            with self.assertRaises((CONTROL.DiagnosticFailure,
                                    RUNNER.diagnostic.DiagnosticFailure,
                                    RUNNER.QualificationFailure)):
                if mutation == "binding_drift":
                    journey.summary_candidate_ids = candidate[:4]
                    journey.validate_summary_window(data, **scope)
                else:
                    CONTROL.summary_window(data, legacy, candidate[:4], scope,
                                           enrolled_base=True)

    def test_v2_pre_upgrade_accepts_absent_fields_while_v3_requires_enrollment(self):
        scope, legacy, _, snapshot = self.summary_fixture()
        old_base = snapshot(0)
        for row in old_base["turns"]:
            for key in CONTROL.SUMMARY_DEFAULTS:
                row.pop(key)
        journey = object.__new__(RUNNER.Journey)
        journey.summary_legacy_ids = legacy
        journey.summary_base_enrolled = False
        journey.validate_summary_base(old_base, **scope)

        scope, legacy, _, snapshot = self.summary_fixture(enrolled_base=True)
        enrolled = snapshot(0)
        journey.summary_legacy_ids = legacy
        journey.summary_candidate_ids = []
        journey.summary_base_enrolled = True
        journey.summary_binding, journey.summary_claim_attempt = None, 0
        journey.validate_summary_base(enrolled, **scope)
        enrolled["turns"][0].pop("summary_sequence")
        with self.assertRaises(RUNNER.diagnostic.DiagnosticFailure):
            journey.validate_summary_base(enrolled, **scope)

    def test_v3_immediate_or_delayed_save_keeps_one_window(self):
        scope, legacy, candidate, snapshot = self.summary_fixture(enrolled_base=True)
        for initial_state in ("saved", "pending"):
            journey = object.__new__(RUNNER.Journey)
            journey.root, journey.expected_model = ROOT, CONTROL.MODEL
            journey.summary_base_enrolled = True
            journey.summary_legacy_ids, journey.summary_candidate_ids = legacy, candidate[:5].copy()
            journey.summary_binding, journey.summary_claim_attempt = None, 0
            journey.summary_saved = None
            journey.private_report, journey.report = {}, {"journey": {}}
            journey.product_input = {"post_adoption_chats": ["fixed"] * 5}
            observations = [initial_state]
            def observe(*args, **kwargs):
                state = observations.pop(0) if observations else "saved"
                return snapshot(len(journey.summary_candidate_ids), state)
            metrics = (f'novelworld_llm_requests_started_total{{service="agent-service",contract="llm-observability-v1",provider="deepseek",'
                       f'model="{CONTROL.MODEL}",operation="memory_summary",mode="sync"}} 1\n').encode()
            with self.subTest(initial_state=initial_state), \
                    mock.patch.object(journey, "authority_snapshot", return_value=json.dumps(
                        {"chat_turns": [], "chat_messages": [], "world_state": {"turn": 11}})), \
                    mock.patch.object(journey, "summary_snapshot", side_effect=observe), \
                    mock.patch.object(journey, "service_metrics", return_value=metrics), \
                    mock.patch.object(journey, "internal_character_context", return_value={"world_revision": [0] * 32}), \
                    mock.patch.object(journey, "assert_chat_revision"), \
                    mock.patch.object(journey, "chat", side_effect=lambda *args: {
                        "turn_id": candidate[len(journey.summary_candidate_ids)]}) as chat:
                journey.complete_prospective_summary("synthetic-token", **scope)
                self.assertEqual(chat.call_count, 5)
                self.assertEqual(journey.summary_binding[0], candidate[2])
                self.assertEqual(journey.summary_saved["source_turn_ids"], legacy + candidate[:3])

    def test_v3_restart_rejects_fence_selection_or_second_dispatch(self):
        scope, legacy, candidate, snapshot = self.summary_fixture(enrolled_base=True)
        for mutation in ("fence", "selection", "extra_dispatch"):
            journey = object.__new__(RUNNER.Journey)
            journey.summary_base_enrolled = True
            journey.summary_legacy_ids, journey.summary_candidate_ids = legacy, candidate[:10].copy()
            journey.summary_binding, journey.summary_claim_attempt = None, 0
            journey.summary_saved = CONTROL.summary_window(
                snapshot(10), legacy, candidate[:10], scope, enrolled_base=True)
            journey.private_report, journey.report = {}, {"journey": {}}
            value = snapshot(11)
            if mutation == "fence":
                next(row for row in value["turns"] if row["summary_sequence"] == 10)[
                    "summary_claim_attempt"] += 1
            with mock.patch.object(journey, "summary_snapshot", return_value=value), \
                    mock.patch.object(journey, "require_summary_calls",
                                      side_effect=RUNNER.QualificationFailure("summary_logical_dispatch_mismatch")
                                      if mutation == "extra_dispatch" else None):
                with self.assertRaises(RUNNER.QualificationFailure):
                    journey.verify_summary_restart(**scope, resumed_turn_id=candidate[10],
                                                    selected=2 if mutation == "selection" else 1)

    def test_v2_cross_schema_only_normalization_and_exact_window_negatives(self):
        scope, legacy, candidate, snapshot = self.summary_fixture()
        before = {"chat_turns": [{"id": item, "status": "completed"} for item in legacy]}
        after = copy.deepcopy(before)
        for row in after["chat_turns"]: row.update(CONTROL.SUMMARY_DEFAULTS)
        self.assertEqual(CONTROL.upgrade_authority(json.dumps(before)),
                         CONTROL.upgrade_authority(json.dumps(after)))
        self.assertNotEqual(CONTROL.canonical(before), CONTROL.canonical(after))
        after["chat_turns"][0]["status"] = "failed"
        self.assertNotEqual(CONTROL.upgrade_authority(json.dumps(before)),
                            CONTROL.upgrade_authority(json.dumps(after)))
        self.assertIsNone(CONTROL.summary_window(snapshot(0), legacy, [], scope))
        saved = CONTROL.summary_window(snapshot(), legacy, candidate[:10], scope)
        self.assertEqual(saved["source_turn_ids"], candidate[:10])
        self.assertEqual(len(saved["source_messages"]), 20)
        mutations = [lambda data: data["turns"][0].update(summary_sequence=1),
                     lambda data: data["turns"][0].pop("summary_sequence"),
                     lambda data: data["turns"][0].pop("summary_state"),
                     lambda data: data["turns"][7].update(summary_sequence=2),
                     lambda data: data["turns"][7].update(reader_identity_type="character"),
                     lambda data: data["messages"][14].update(turn_id=candidate[1]),
                     lambda data: data["messages"][14].update(role="character"),
                     lambda data: data["messages"][14].update(persona_source_chapter_high_water=None),
                     lambda data: data["mid"][0].update(id=str(uuid.uuid4())),
                     lambda data: data["mid"][0].update(chapter_number=3),
                     lambda data: data["mid"][0].update(persona_source_chapter_high_water=3),
                     lambda data: data["mid"].append(copy.deepcopy(data["mid"][0])),
                     lambda data: data["turns"][15].update(summary_state="saved"),
                     lambda data: data["turns"][16].update(summary_claim_attempt=0)]
        for mutate in mutations:
            data = snapshot(); mutate(data)
            with self.assertRaises(CONTROL.DiagnosticFailure):
                CONTROL.summary_window(data, legacy, candidate[:10], scope)
        wrong = candidate[:10].copy(); wrong[0] = str(uuid.uuid4())
        with self.assertRaises(CONTROL.DiagnosticFailure):
            CONTROL.summary_window(snapshot(), legacy, wrong, scope)

    def test_v2_actual_extra_chat_branch_and_restart_use_one_window(self):
        scope, legacy, candidate, snapshot = self.summary_fixture()
        journey = object.__new__(RUNNER.Journey)
        journey.root, journey.expected_model = ROOT, CONTROL.MODEL
        journey.summary_legacy_ids, journey.summary_candidate_ids = legacy, candidate[:5].copy()
        journey.private_report, journey.report = {}, {"journey": {}}
        journey.product_input = RUNNER.load_product_input(
            ROOT / CONTROL.product_fixture(CONTROL.REGISTRATION_SCHEMA_V2), prospective=True)
        reads, dispatched, resumed = [], [], [False]
        def observe(*args, **kwargs):
            reads.append(len(journey.summary_candidate_ids))
            return snapshot(len(journey.summary_candidate_ids))
        def metrics(*args):
            logical = int(len(journey.summary_candidate_ids) >= 10 and not resumed[0])
            dispatched.append(logical)
            return (f'novelworld_llm_requests_started_total{{service="agent-service",contract="llm-observability-v1",provider="deepseek",'
                    f'model="{CONTROL.MODEL}",operation="memory_summary",mode="sync"}} {logical}\n'
                    f'novelworld_llm_attempts_total{{service="agent-service",contract="llm-observability-v1",provider="deepseek",'
                    f'model="{CONTROL.MODEL}",operation="memory_summary",mode="sync",status="success"}} {logical * 2}\n').encode()
        with mock.patch.object(journey, "authority_snapshot", return_value=json.dumps(
                    {"chat_turns": [], "chat_messages": [], "world_state": {"turn": 11}, "journal": list(range(11))})), \
                mock.patch.object(journey, "summary_snapshot", side_effect=observe), \
                mock.patch.object(journey, "service_metrics", side_effect=metrics), \
                mock.patch.object(journey, "internal_character_context", return_value={"world_revision": [0] * 32}), \
                mock.patch.object(journey, "assert_chat_revision") as revision, \
                mock.patch.object(journey, "chat", side_effect=lambda *args: {"turn_id": candidate[len(journey.summary_candidate_ids)]}) as chat:
            journey.complete_prospective_summary("synthetic-token", **scope)
            self.assertEqual(chat.call_count, 5)
            self.assertEqual(revision.call_count, 5)
            self.assertEqual(reads, [5, 6, 7, 8, 9, 10])
            self.assertEqual(len(snapshot(10)["messages"]), 34)
            self.assertEqual(dispatched, [0, 0, 0, 0, 0, 1])
            resumed[0] = True
            result = journey.chat("synthetic-token", scope["novel_id"], scope["character_id"], "resume")
            journey.verify_summary_restart(**scope, resumed_turn_id=result["turn_id"], selected=1)
            self.assertEqual(len(snapshot(11)["messages"]), 36)
            self.assertEqual(len(journey.summary_legacy_ids + journey.summary_candidate_ids), 18)
            self.assertEqual(len(journey.product_input["world_actions"]), 12)
            self.assertEqual(dispatched[-1], 0)
            self.assertEqual(journey.report["journey"]["summary_logical_calls"], 1)

    def test_v2_terminal_and_timeout_do_not_make_up_chats(self):
        for state in ("failed", "unknown", "pending"):
            scope, legacy, candidate, snapshot = self.summary_fixture()
            journey = object.__new__(RUNNER.Journey)
            journey.summary_legacy_ids, journey.summary_candidate_ids = legacy, candidate[:5].copy()
            journey.product_input = {"post_adoption_chats": ["fixed"] * 5}
            clock = [0.0]
            with mock.patch.object(journey, "authority_snapshot", return_value=json.dumps(
                        {"chat_turns": [], "chat_messages": [], "world_state": {"turn": 11}})), \
                    mock.patch.object(journey, "summary_snapshot", side_effect=lambda *a, **k: snapshot(len(journey.summary_candidate_ids), state)), \
                    mock.patch.object(journey, "require_summary_calls"), \
                    mock.patch.object(journey, "internal_character_context", return_value={"world_revision": [0] * 32}), \
                    mock.patch.object(journey, "assert_chat_revision"), \
                    mock.patch.object(journey, "chat", side_effect=lambda *a: {"turn_id": candidate[len(journey.summary_candidate_ids)]}) as chat, \
                    mock.patch.object(RUNNER.time, "monotonic", side_effect=lambda: clock[0]), \
                    mock.patch.object(RUNNER.time, "sleep", side_effect=lambda _: clock.__setitem__(0, 400.0)):
                with self.assertRaisesRegex((RUNNER.QualificationFailure, RUNNER.diagnostic.DiagnosticFailure),
                                            "summary_window_(terminal|timeout)"):
                    journey.complete_prospective_summary("synthetic-token", **scope)
                self.assertEqual(chat.call_count, 5)
                self.assertEqual(len(journey.summary_candidate_ids), 10)

    def test_v2_restart_rejects_fence_source_or_selection_drift(self):
        scope, legacy, candidate, snapshot = self.summary_fixture()
        for mutation in ("fence", "source", "selection", "extra_dispatch"):
            journey = object.__new__(RUNNER.Journey)
            journey.summary_legacy_ids, journey.summary_candidate_ids = legacy, candidate[:10].copy()
            journey.summary_saved = CONTROL.summary_window(snapshot(), legacy, candidate[:10], scope)
            journey.private_report, journey.report = {}, {"journey": {}}
            value = snapshot(11)
            if mutation == "fence": value["turns"][16]["summary_claim_attempt"] += 1
            if mutation == "source": value["messages"][14]["content"] = "changed source"
            with mock.patch.object(journey, "summary_snapshot", return_value=value), \
                    mock.patch.object(journey, "require_summary_calls",
                                      side_effect=RUNNER.QualificationFailure("summary_logical_dispatch_mismatch")
                                      if mutation == "extra_dispatch" else None):
                with self.assertRaises(RUNNER.QualificationFailure):
                    journey.verify_summary_restart(**scope, resumed_turn_id=candidate[10],
                                                    selected=2 if mutation == "selection" else 1)

    def test_v2_summary_snapshot_is_bounded_and_scope_checked(self):
        scope, _, _, snapshot = self.summary_fixture()
        journey = object.__new__(RUNNER.Journey)
        journey.prefix = "nwq-abcdef1234"
        with mock.patch.object(RUNNER.diagnostic, "bounded_command",
                               return_value=CONTROL.canonical(snapshot())) as command:
            journey.summary_snapshot(**scope, timeout=1.5)
            self.assertEqual(command.call_args.kwargs["timeout"], 1.5)
            self.assertIn("PGOPTIONS=-c statement_timeout=3000", command.call_args.args[0])
            self.assertIn(b":'user_id'::uuid", command.call_args.kwargs["stdin"])
            self.assertNotIn(scope["user_id"].encode(), command.call_args.kwargs["stdin"])
            command.reset_mock()
            with self.assertRaises(RUNNER.QualificationFailure):
                journey.summary_snapshot(**{**scope, "user_id": "untrusted'"})
            command.assert_not_called()

    @unittest.skipUnless(os.environ.get("NW_H4_TEST_POSTGRES"), "isolated PostgreSQL opt-in required")
    def test_v2_summary_snapshot_real_postgres_schema(self):
        """Use actual public column types, session-local tables and rollback only.

        NW_H4_TEST_POSTGRES names an already-owned migrated PostgreSQL container
        with the journey's novel/novel_world defaults (override via
        NW_H4_TEST_PGUSER/NW_H4_TEST_PGDATABASE). No service is started.
        """
        scope, legacy, candidate, snapshot = self.summary_fixture()
        journey = object.__new__(RUNNER.Journey)
        journey.prefix = "nwq-schema-probe"
        bounded = RUNNER.diagnostic.bounded_command
        raw = None

        def execute(command, *, stdin, timeout):
            # The production method supplies the SQL and scope bindings verbatim.
            command = list(command)
            command[command.index("psql") - 1] = os.environ["NW_H4_TEST_POSTGRES"]
            command[command.index("-U") + 1] = os.environ.get("NW_H4_TEST_PGUSER", "novel")
            command[command.index("-d") + 1] = os.environ.get("NW_H4_TEST_PGDATABASE", "novel_world")
            command += ["-q", "-v", "probe_fixture=" + json.dumps(raw)]
            setup = b"""BEGIN;
SET LOCAL standard_conforming_strings = on;
DO $$ BEGIN
  IF EXISTS (SELECT 1 FROM pg_attribute
             WHERE attrelid = 'public.chat_messages'::regclass
               AND attname = 'persona_source_chapter_high_water' AND NOT attisdropped) THEN
    RAISE EXCEPTION 'message provenance must come from the turn';
  END IF;
END $$;
CREATE TEMP TABLE chat_turns AS SELECT * FROM public.chat_turns WITH NO DATA;
CREATE TEMP TABLE chat_messages AS SELECT * FROM public.chat_messages WITH NO DATA;
CREATE TEMP TABLE character_memories AS SELECT * FROM public.character_memories WITH NO DATA;
INSERT INTO chat_turns SELECT * FROM jsonb_populate_recordset(NULL::chat_turns, :'probe_fixture'::jsonb->'turns');
INSERT INTO chat_messages SELECT * FROM jsonb_populate_recordset(NULL::chat_messages, :'probe_fixture'::jsonb->'messages');
INSERT INTO character_memories SELECT * FROM jsonb_populate_recordset(NULL::character_memories, :'probe_fixture'::jsonb->'mid');
"""
            return bounded(command, stdin=setup + stdin + b"ROLLBACK;\n", timeout=timeout)

        with mock.patch.object(RUNNER.diagnostic, "bounded_command", side_effect=execute):
            for count in (0, 10, 11):
                raw = snapshot(count)
                for row in raw["messages"]:
                    row.pop("persona_source_chapter_high_water")
                actual = journey.summary_snapshot(**scope)
                saved = CONTROL.summary_window(actual, legacy, candidate[:count], scope)
                self.assertEqual(saved is not None, count >= 10)
                projected = {row["id"]: row for row in actual["messages"]}
                for row in raw["messages"]:
                    self.assertTrue(all(projected[row["id"]][key] == value for key, value in row.items()))
                    self.assertEqual(projected[row["id"]]["persona_source_chapter_high_water"], 4)
            for field, wrong in (("user_id", str(uuid.uuid4())), ("novel_id", str(uuid.uuid4())),
                                 ("character_id", str(uuid.uuid4())), ("turn_id", str(uuid.uuid4())),
                                 ("reader_identity", "different reader"), ("chapter_context", 3)):
                raw = snapshot()
                for row in raw["messages"]:
                    row.pop("persona_source_chapter_high_water")
                raw["messages"][14][field] = wrong
                actual = journey.summary_snapshot(**scope)
                with self.assertRaises(CONTROL.DiagnosticFailure, msg=field):
                    CONTROL.summary_window(actual, legacy, candidate[:10], scope)
                if field in ("reader_identity", "chapter_context", "turn_id"):
                    row = next(row for row in actual["messages"] if row["id"] == raw["messages"][14]["id"])
                    self.assertEqual(row[field], wrong)
                    self.assertIsNone(row["persona_source_chapter_high_water"])

    @unittest.skipUnless(
        os.environ.get("NW_H4_TEST_POSTGRES_DISPOSABLE") == "1",
        "dedicated disposable PostgreSQL required",
    )
    def test_player_entry_checkpoint_uses_latest_source_visible_location(self):
        container = os.environ["NW_H4_TEST_POSTGRES"]
        user = os.environ.get("NW_H4_TEST_PGUSER", "novel")
        database = os.environ.get("NW_H4_TEST_PGDATABASE", "novel_world")
        novel_id, uploader_id = str(uuid.uuid4()), str(uuid.uuid4())

        def psql(sql):
            result = subprocess.run(
                ["docker", "exec", "-e",
                 "PGOPTIONS=-c statement_timeout=8000 -c lock_timeout=2000",
                 container, "psql", "-Xq", "-U", user, "-d", database,
                 "-v", "ON_ERROR_STOP=1", "-At", "-c", sql],
                check=False, capture_output=True, text=True, timeout=10,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            return result.stdout.strip()

        def model(chapter, future_chapter=None):
            evidence = {"provenance": [{"chapter_number": chapter,
                                         "excerpt": f"source-{chapter}"}],
                        "confidence": 1.0}
            location_evidence = copy.deepcopy(evidence)
            if future_chapter is not None:
                location_evidence["provenance"].append(
                    {"chapter_number": future_chapter,
                     "excerpt": f"source-{future_chapter}"}
                )
            return {
                "arcs": [{"id": "arc-1", "title": "Arc", "summary": "Arc",
                          "event_ids": ["event-1"], "evidence": evidence}],
                "events": [{"id": "event-1", "sequence": 1, "summary": "Event",
                            "caused_by": [], "location_ids": ["location-1"],
                            "character_ids": [], "faction_ids": [], "evidence": evidence}],
                "locations": [{"id": "location-1", "name": "Location",
                               "description": "Location", "evidence": location_evidence}],
                "factions": [], "world_rules": [], "character_goals": [],
                "relationships": [], "deaths": [], "unresolved_threads": [],
                "ending": {"summary": "Ending", "character_states": {},
                           "faction_states": {}, "location_states": {},
                           "unresolved_thread_ids": [], "evidence": evidence},
            }

        values = [json.dumps(value, separators=(",", ":")) for value in (
            model(1), model(2, 3), model(3)
        )]
        seed = f"""
INSERT INTO novels (id, user_id, title, total_chapters, status)
VALUES ('{novel_id}', '{uploader_id}', 'checkpoint probe', 4, 'ready');
INSERT INTO chapters (novel_id, chapter_number, content, is_key_node) VALUES
  ('{novel_id}', 1, 'source-1', TRUE),
  ('{novel_id}', 2, 'source-2', TRUE),
  ('{novel_id}', 3, 'source-3', FALSE),
  ('{novel_id}', 4, 'source-4', FALSE);
INSERT INTO characters (novel_id, name, first_appearance_chapter)
VALUES ('{novel_id}', 'Probe Character', 1);
INSERT INTO canon_story_models
  (novel_id, model_version, schema_version, prompt_version, content) VALUES
  ('{novel_id}', 1, 1, 'checkpoint-probe-v1', $model${values[0]}$model$::jsonb),
  ('{novel_id}', 2, 1, 'checkpoint-probe-v2', $model${values[1]}$model$::jsonb);
"""
        journey = object.__new__(RUNNER.Journey)
        journey.prefix = "rewritten-by-test"
        bounded_command = RUNNER.diagnostic.bounded_command

        def run_in_disposable_postgres(command, **kwargs):
            rewritten = list(command)
            self.assertEqual(kwargs.get("timeout"), 10)
            self.assertIn("PGOPTIONS=-c statement_timeout=8000 -c lock_timeout=2000", rewritten)
            rewritten[rewritten.index("psql") - 1] = container
            rewritten[rewritten.index("-U") + 1] = user
            rewritten[rewritten.index("-d") + 1] = database
            return bounded_command(rewritten, **kwargs)

        try:
            psql(seed)
            with mock.patch.object(
                RUNNER.diagnostic, "bounded_command", side_effect=run_in_disposable_postgres
            ):
                self.assertEqual(
                    journey.player_entry_checkpoint(
                        novel_id, 4, "player_entry_has_no_location"
                    ),
                    2,
                )
                psql(
                    "INSERT INTO canon_story_models "
                    "(novel_id, model_version, schema_version, prompt_version, content) "
                    f"VALUES ('{novel_id}', 3, 1, 'checkpoint-probe-v3', "
                    f"$model${values[2]}$model$::jsonb)"
                )
                for code in (
                    "player_entry_has_no_location",
                    "compatibility_player_entry_has_no_location",
                ):
                    with self.subTest(code=code), self.assertRaisesRegex(
                        RUNNER.QualificationFailure, f"^{code}$"
                    ):
                        journey.player_entry_checkpoint(novel_id, 4, code)
                psql(
                    "UPDATE chapters SET is_key_node = (chapter_number = 4) "
                    f"WHERE novel_id = '{novel_id}'"
                )
                for code in (
                    "player_entry_has_no_location",
                    "compatibility_player_entry_has_no_location",
                ):
                    with self.subTest(final_only=code), self.assertRaisesRegex(
                        RUNNER.QualificationFailure, "^branch_checkpoint_unusable$"
                    ):
                        journey.player_entry_checkpoint(novel_id, 4, code)

                reverse_citations = json.dumps(model(3, 2), separators=(",", ":"))
                psql(
                    "INSERT INTO canon_story_models "
                    "(novel_id, model_version, schema_version, prompt_version, content) "
                    f"VALUES ('{novel_id}', 4, 1, 'checkpoint-probe-v4', "
                    f"$model${reverse_citations}$model$::jsonb)"
                )
                expected = (
                    "canonical_key_node_missing", None, 2, 2,
                    3, 3, 2, 2,
                    "branch_checkpoint_unusable", None, 2, 2,
                    3, 3, 2, 2,
                )
                for mask, checkpoint in enumerate(expected):
                    psql(
                        f"UPDATE chapters SET is_key_node = ((1 << (chapter_number - 1)) & {mask}) <> 0 "
                        f"WHERE novel_id = '{novel_id}'"
                    )
                    for code in ("player_entry_has_no_location",
                                 "compatibility_player_entry_has_no_location"):
                        with self.subTest(key_mask=mask, code=code):
                            if isinstance(checkpoint, int):
                                self.assertEqual(journey.player_entry_checkpoint(novel_id, 4, code),
                                                 checkpoint)
                            else:
                                with self.assertRaisesRegex(
                                    RUNNER.QualificationFailure, f"^{checkpoint or code}$"
                                ):
                                    journey.player_entry_checkpoint(novel_id, 4, code)
        finally:
            self.assertEqual(
                psql(
                    f"DELETE FROM novels WHERE id = '{novel_id}'; "
                    "DELETE FROM erasure_records WHERE subject_type = 'novel' "
                    f"AND subject_id = '{novel_id}'; "
                    "SELECT (SELECT count(*) FROM canon_story_models "
                    f"WHERE novel_id = '{novel_id}') || ':' || "
                    f"(SELECT count(*) FROM chapters WHERE novel_id = '{novel_id}') || ':' || "
                    f"(SELECT count(*) FROM characters WHERE novel_id = '{novel_id}') || ':' || "
                    f"(SELECT count(*) FROM novels WHERE id = '{novel_id}') || ':' || "
                    "(SELECT count(*) FROM erasure_records WHERE subject_type = 'novel' "
                    f"AND subject_id = '{novel_id}')"
                ),
                "0:0:0:0:0",
            )

    def test_player_entry_location_preserves_slice_errors(self):
        for code in (
            "player_entry_has_no_location",
            "compatibility_player_entry_has_no_location",
        ):
            for response in ({"locations": [None]}, []):
                with self.subTest(code=code, response=response), self.assertRaisesRegex(
                    RUNNER.QualificationFailure, f"^{code}$"
                ):
                    RUNNER.Journey.player_entry_location(response, code)
        self.assertEqual(
            RUNNER.Journey.player_entry_location(
                {"locations": [{"id": "location-1"}]}, "unused"
            ),
            "location-1",
        )

    def test_v2_report_identity_and_numeric_only_summary_evidence(self):
        self.value["schema"] = CONTROL.REGISTRATION_SCHEMA_V2
        self.value["network_subnet"] = None
        self.value["product_fixture_sha256"] = CONTROL.digest(
            (ROOT / CONTROL.product_fixture(CONTROL.REGISTRATION_SCHEMA_V2)).read_bytes())
        journey = self.journey()
        private_id = str(uuid.uuid4())
        journey.report["journey"].update(legacy_chat_turns=7, prospective_chat_turns=11,
                                        summary_logical_calls=1, summary_memory_id=private_id)
        journey.private_report["prospective_summary_before_restart"] = {"content": "private-summary"}
        public = journey.public_report()
        self.assertEqual(public["report_kind"], "h4-vision-diagnostic-v2")
        self.assertEqual(public["schema_version"], 3)
        self.assertEqual(public["aggregate"]["counts"]["summary_logical_calls"], 1)
        self.assertNotIn(private_id, json.dumps(public))
        self.assertNotIn("private-summary", json.dumps(public))
        self.assertIsNone(journey.report["policy_identity"]["qualification"])
        self.assertIsNone(journey.report["policy_identity"]["extraction"])

    def test_v2_final_observation_rejects_extra_logical_summary_generation(self):
        journey = self.journey()
        journey.prospective_summary, journey.summary_saved = True, {"saved": True}
        summary = {"counter_totals": [{"service": "agent-service", "operation": "memory_summary",
                                     "counter": "requests_started.total", "value": 2}]}
        parser = mock.Mock()
        parser.verify_many.return_value = {"passed": True}
        with mock.patch.object(journey, "collect_metrics"), \
                mock.patch.object(journey, "collect_response_models"), \
                mock.patch.object(RUNNER, "verify_response_models", return_value={}), \
                mock.patch.object(RUNNER, "summarize_metrics", return_value=summary), \
                mock.patch.object(RUNNER, "load_metric_parser", return_value=parser):
            with self.assertRaisesRegex(RUNNER.QualificationFailure, "summary_logical_dispatch_mismatch"):
                journey.finalize_observability("diagnostic-terminal")


if __name__ == "__main__":
    unittest.main()
