#!/usr/bin/env python3
"""Exercise the full restore script with real artifacts and a Docker substitute.

Only the dotenv test uses the real Compose parser. No Docker daemon or database
is contacted. The backup_restore integration suite checks SQL against PostgreSQL.
"""
import gzip
import hashlib
from itertools import product
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
SCRIPT = Path(sys.argv.pop(1)).resolve() if len(sys.argv) > 1 else ROOT / "infra/backup/restore.sh"
TOKEN = "11111111-1111-4111-8111-111111111111"
KEY = "SyntheticRestoreRegressionKeyOnly123456"
DOCKER = r'''#!/usr/bin/env python3
import json, os, sys
from pathlib import Path
a = sys.argv[1:]
scenario = os.environ["RESTORE_TEST_SCENARIO"]
target = os.environ["POSTGRES_CONTAINER"]
log_path = Path(os.environ["RESTORE_TEST_LOG"])
sql = a[a.index("-c") + 1] if a[0] == "exec" and "-c" in a else None
stage = None
if a[0] == "compose" and a[-3:] == ["run", "--rm", "postgres-migrate"]:
    prior = log_path.read_text().splitlines()
    stage = "replay" if any(json.loads(line)[1] == "schema" for line in prior) else "schema"
elif a[0] == "exec" and sql is None:
    payload = sys.stdin.read()
    fields = "(subject_type, subject_id, user_id, erased_at, had_source)"
    if (f"\nCOPY staged_erasure {fields} FROM stdin;\n" in payload
            and f"\nINSERT INTO public.erasure_records {fields}\n" in payload):
        stage = "journal"
        log_path.with_suffix(".sql").write_text(payload)
elif sql == ("SELECT token || ' parent=' || COALESCE(parent::pg_catalog.text, 'absent')"
             "\n     FROM public.database_lineage"):
    stage = "lineage"
with log_path.open("a") as log:
    log.write(json.dumps([a, stage]) + "\n")
pg, writer, replica = "a" * 64, "c" * 64, "d" * 64
if a[0] == "compose":
    if "config" in a: sys.exit(1 if scenario == "config_error" else 0)
    if "ps" in a:
        if scenario == "compose_error": sys.exit(1)
        if a[-1] == "postgres":
            if scenario == "missing_postgres": sys.exit(0)
            if scenario == "ambiguous_postgres": print(pg + "\n" + "b" * 64)
            else: print(pg)
        elif "--services" not in a:
            if scenario == "inventory_error": sys.exit(1)
            if scenario != "absent_writers": print(writer)
            if scenario == "running_replica": print(replica)
            if scenario == "running_migrator" and "postgres-migrate" in a: print(replica)
        sys.exit(0)
    if stage in ("schema", "replay"):
        sys.exit(73 if stage == os.environ["RESTORE_TEST_FAILURE"] else 0)
elif a[0] == "inspect":
    fmt, name = a[a.index("--format") + 1], a[-1]
    if fmt == "{{.Id}}":
        if scenario == "postgres_inspect_error" and name == pg: sys.exit(1)
        if scenario == "target_inspect_error" and name == target: sys.exit(1)
        print("b" * 64 if scenario == "mismatched_postgres" and name == target else pg)
        sys.exit(0)
    if fmt == "{{.State.Status}}" and name in (writer, replica):
        if scenario == "writer_inspect_error": sys.exit(1)
        if name == replica: print("running")
        else: print({"running": "running", "paused": "paused",
                     "restarting": "restarting", "unknown_state": "unknown"}.get(scenario, "exited"))
        sys.exit(0)
    if fmt == "{{.State.Health.Status}}" and name == target:
        if scenario == "health_inspect_error": sys.exit(1)
        print("starting" if scenario == "unhealthy" else "healthy"); sys.exit(0)
    # Old fixed-name lookup models an unrelated default deployment.
    if fmt == "{{.State.Running}}" and name.startswith("novel-"):
        print("true" if scenario == "unrelated_running" else "false"); sys.exit(0)
elif a[0] == "exec":
    if sql is not None:
        if "SELECT token FROM" in sql:
            print("33333333-3333-4333-8333-333333333333" if
                  os.environ["RESTORE_TEST_DISASTER"] == "True" else
                  "11111111-1111-4111-8111-111111111111")
        elif "::pg_catalog.timestamptz <=" in sql:
            print("t")
        elif stage == "lineage": print("22222222-2222-4222-8222-222222222222 parent=11111111-1111-4111-8111-111111111111")
        elif sql.startswith("SELECT "): print("2026-09-01 00:00:01+00")
        elif not sql.startswith(("COPY ", "DROP DATABASE ", "CREATE DATABASE ")): sys.exit(91)
    sys.exit(0)
sys.exit(92)
'''


class RestorePreflight(unittest.TestCase):
    def test_diagnostic_dotenv_syntax_cannot_bypass_release_or_restore_guards(self):
        # Actual Compose parser and actual shell entrypoints, but no container or DB.
        with tempfile.TemporaryDirectory(prefix="nw-diagnostic-mode-") as directory:
            root = Path(directory)
            clean_env = {"PATH": os.environ["PATH"],
                         "GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "safe.directory",
                         "GIT_CONFIG_VALUE_0": str(root)}
            subprocess.run(["git", "init", "--quiet", str(root)], env=clean_env,
                           check=True, capture_output=True, timeout=5)
            compose = root / "compose.yml"
            compose.write_text("services:\n  fixture:\n    image: unused\n    environment:\n"
                               "      LLM_DIAGNOSTIC_BUDGET_ID: ${LLM_DIAGNOSTIC_BUDGET_ID:-}\n")
            env_file = root / ".env"
            state = root / "state"
            state.mkdir()
            pending = state / "rollback.pending"
            pending.write_text("must remain untouched")
            release_env = dict(clean_env, RELEASE_STATE_DIR=str(state),
                               RELEASE_COMPOSE_PROJECT="nwq-0123456789",
                               RELEASE_CONTAINER_PREFIX="nwq-0123456789",
                               RELEASE_HTTP_BIND="127.0.0.1", RELEASE_HTTP_PORT="18080")
            for assignment in (f"LLM_DIAGNOSTIC_BUDGET_ID={TOKEN}",
                               f"export LLM_DIAGNOSTIC_BUDGET_ID={TOKEN}",
                               f"  LLM_DIAGNOSTIC_BUDGET_ID={TOKEN}",
                               f"LLM_DIAGNOSTIC_BUDGET_ID = {TOKEN}"):
                with self.subTest(assignment=assignment):
                    env_file.write_text(assignment + "\n")
                    resolved = subprocess.run(["docker", "compose", "--env-file", str(env_file),
                                               "-f", str(compose), "config", "--format", "json"],
                                              env=clean_env, capture_output=True, timeout=10)
                    self.assertEqual(resolved.returncode, 0)
                    self.assertEqual(json.loads(resolved.stdout)["services"]["fixture"]["environment"]
                                     ["LLM_DIAGNOSTIC_BUDGET_ID"], TOKEN)
                    for command in (["restore"], ["preflight", str(root / "missing.env")]):
                        result = subprocess.run(["bash", str(ROOT / "infra/docker/release.sh"), *command],
                                                cwd=root, env=release_env, capture_output=True, timeout=10)
                        self.assertNotEqual(result.returncode, 0)
                        self.assertIn(b"diagnostic", result.stderr)
                        self.assertEqual(result.stdout, b"")
                    result = subprocess.run(["bash", str(SCRIPT), "--manifest", str(root / "missing"),
                                             "--env-file", str(env_file)],
                                            env=clean_env, capture_output=True, timeout=5)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(b"diagnostic budget cannot restore and resume", result.stderr)
                    self.assertEqual(pending.read_text(), "must remain untouched")
                    self.assertEqual({item.name for item in state.iterdir()}, {"rollback.pending"})
            env_file.write_text("LLM_DIAGNOSTIC_BUDGET_ID=\nLLM_DIAGNOSTIC_BUDGET_LIMITS=\n")
            result = subprocess.run(["bash", str(ROOT / "infra/docker/release.sh"),
                                     "preflight", str(root / "missing.env")],
                                    cwd=root, env=release_env, capture_output=True, timeout=5)
            self.assertEqual(result.returncode, 0, result.stderr)

    @classmethod
    def setUpClass(cls):
        cls.directory = tempfile.TemporaryDirectory(prefix="nw-restore-preflight-")
        cls.addClassCleanup(cls.directory.cleanup)
        cls.path = Path(cls.directory.name)
        (cls.path / "bin").mkdir()
        docker = cls.path / "bin/docker"
        docker.write_text(DOCKER)
        docker.chmod(0o700)
        cls.env = {"BACKUP_ENCRYPTION_KEY": KEY,
                   "PATH": str(cls.path / "bin") + os.pathsep + os.environ["PATH"]}
        # Empty account inventory keeps this command-boundary fixture small.
        dump = ("COPY public.users (id, role) FROM stdin;\n\\.\n"
                "COPY public.database_lineage (token, parent) FROM stdin;\n"
                f"{TOKEN}\t\\N\n\\.\n").encode()
        cls.manifest = cls.write_artifacts(cls.path, dump, b"")

    @classmethod
    def write_artifacts(cls, root, dump, erasure):
        fields = ["schema=backup-artifact-v1", "covered_through=2026-09-01 00:00:00+00",
                  f"lineage_token={TOKEN}"]
        for kind, data in (("dump", dump), ("erasure", erasure)):
            artifact = root / f"{kind}.gz.enc"
            subprocess.run(["openssl", "enc", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                            "-salt", "-pass", "env:BACKUP_ENCRYPTION_KEY", "-out", str(artifact)],
                           input=gzip.compress(data), env=cls.env, check=True)
            fields += [f"{kind}={artifact.name}",
                       f"{kind}_sha256={hashlib.sha256(artifact.read_bytes()).hexdigest()}"]
        manifest = root / "backup.manifest"
        manifest.write_text("\n".join(fields) + "\n")
        return manifest

    def run_restore(self, scenario, target="nwq-0123456789-postgres", failure="",
                    *, manifest=None, decisions=None):
        case = self.path / (f"{scenario}-{failure}" if failure else scenario)
        case.mkdir()
        env_file = case / "preserved environment.env"
        original = ("JWT_SECRET=SyntheticOnly123456789012345678901234\n"
                    "RUNTIME_CONFIG_KEY=" + "a" * 64 + "\n"
                    "INTERNAL_SERVICE_TOKEN=SyntheticOnlyInternalToken1234567890\n")
        env_file.write_text(original)
        env_file.chmod(0o600)
        log = case / "docker.jsonl"
        command = ["bash", str(SCRIPT), "--manifest", str(manifest or self.manifest),
                   "--env-file", str(env_file)]
        if decisions is not None:
            decision_file = case / "decisions"
            decision_file.write_text("operator=fixture\n" + decisions)
            command += ["--decisions", str(decision_file)]
        result = subprocess.run(command,
                                env=dict(self.env, POSTGRES_CONTAINER=target,
                                         RESTORE_TEST_SCENARIO=scenario, RESTORE_TEST_LOG=str(log),
                                         RESTORE_TEST_FAILURE=failure,
                                         RESTORE_TEST_DISASTER=str(manifest is not None)),
                                stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=30)
        calls, stages = zip(*(json.loads(line) for line in log.read_text().splitlines()))
        return result, calls, tuple(stage for stage in stages if stage), env_file, original

    def test_disaster_decisions_apply_only_to_uncovered_accounts(self):
        covered, keep, drop, unknown = (
            f"00000000-0000-4000-8000-{i:012d}" for i in range(1, 5)
        )
        artifact = self.path / "subjects"
        artifact.mkdir()
        dump = ("COPY public.users (id, role) FROM stdin;\n"
                f"{covered}\tadmin\n{keep}\tuser\n{drop}\tuser\n\\.\n"
                "COPY public.database_lineage (token, parent) FROM stdin;\n"
                f"{TOKEN}\t\\N\n\\.\n").encode()
        # A novel and an uncovered account deliberately share a UUID.
        stamp = "2026-09-01 00:00:00+00"
        fact_rows = [f"novel\t{keep}\t{drop}\t{stamp}\tt",
                     f"user\t{covered}\t{covered}\t{stamp}\tf"]
        manifest = self.write_artifacts(artifact, dump, ("\n".join(fact_rows) + "\n").encode())
        mixed = f"retain {keep}\nerase {drop}\n"
        for name, decisions, error, erased in (
            ("absent", None, "supply --decisions", ()),
            ("missing", f"retain {keep}\nadmin={keep}\n", "undecided", ()),
            ("duplicate", mixed + f"erase {drop}\n", "same account twice", ()),
            ("unknown", mixed + f"erase {unknown}\n", "not in the artifact", ()),
            ("covered", mixed + f"retain {covered}\n", "covered by a collected erasure", ()),
            ("no-admin", mixed, "leave no administrator", ()),
            ("erased-admin", mixed + f"admin={drop}\n", "not a retained account", ()),
            ("promote", mixed + f"admin={keep}\n", None, (drop,)),
            ("erase-all", f"erase {keep}\nerase {drop}\n", None, (keep, drop)),
        ):
            with self.subTest(name=name):
                result, calls, stages, env_file, original = self.run_restore(
                    name, manifest=manifest, decisions=decisions,
                )
                sql_file = env_file.with_name("docker.sql")
                if error:
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(error, result.stderr)
                    self.assertFalse(any("DROP DATABASE" in arg for call in calls for arg in call))
                    self.assertFalse(sql_file.exists())
                    self.assertEqual(stages, ())
                    self.assertEqual(env_file.read_text(), original)
                    continue
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(stages, ("schema", "journal", "replay", "lineage"))
                sql = sql_file.read_text()
                staged = sql.split("FROM stdin;\n", 1)[1].split("\\.\n", 1)[0].splitlines()
                self.assertEqual(staged, fact_rows)
                self.assertEqual(
                    [line for line in sql.splitlines()
                     if line.startswith("INSERT INTO public.erasure_records") and " VALUES " in line],
                    ["INSERT INTO public.erasure_records (subject_type, subject_id, user_id)"
                     f" VALUES ('user', '{user}', '{user}')"
                     " ON CONFLICT (subject_type, subject_id) DO NOTHING;" for user in erased],
                )
                attestations = [line for line in sql.splitlines()
                                if line.startswith("INSERT INTO public.restore_attestations")]
                self.assertEqual(len(attestations), 3)
                for account, decision in (
                    (covered, "replayed"), (keep, "erase" if keep in erased else "retain"),
                    (drop, "erase"),
                ):
                    self.assertTrue(any(f"VALUES ('{account}', '{decision}'," in line
                                        for line in attestations))
                promotion = f"UPDATE public.users SET role = 'admin' WHERE id = '{keep}';"
                self.assertEqual(promotion in sql, name == "promote")

    def test_failed_or_unsafe_discovery_never_reaches_database(self):
        scenarios = ("config_error", "compose_error", "missing_postgres", "ambiguous_postgres",
                     "mismatched_postgres", "postgres_inspect_error", "target_inspect_error",
                     "inventory_error", "writer_inspect_error", "running", "paused",
                     "restarting", "running_replica", "running_migrator", "unknown_state",
                     "health_inspect_error", "unhealthy")
        for scenario in scenarios:
            with self.subTest(scenario=scenario):
                result, calls, _, env_file, original = self.run_restore(scenario)
                self.assertNotEqual(result.returncode, 0, result.stdout)
                self.assertFalse(any(call[0] == "exec" for call in calls), calls)
                self.assertFalse(any("run" in call for call in calls), calls)
                self.assertEqual(env_file.read_text(), original)
                self.assertFalse(list(env_file.parent.glob("*.pre-restore.*")))

    def test_stopped_selected_deployment_keeps_one_context_through_restore(self):
        contexts = (("default", "novel-postgres"),
                    ("unrelated_running", "nwq-0123456789-postgres"),
                    ("absent_writers", "nwq-0123456789-postgres"))
        stages = ("schema", "journal", "replay", "lineage")
        for (scenario, target), failure in product(contexts, ("", "schema", "replay")):
            with self.subTest(scenario=scenario, failure=failure):
                result, calls, observed, env_file, original = self.run_restore(scenario, target, failure)
                compose_calls = [call for call in calls if call[0] == "compose"]
                self.assertTrue(compose_calls)
                for call in compose_calls:
                    self.assertEqual(call[1:3], ["--env-file", str(env_file)])
                announcements = ("restore: complete.", "start the mode-aware deployment")
                for announcement in announcements:
                    self.assertEqual(announcement in result.stdout + result.stderr, not failure, announcement)
                self.assertEqual(result.returncode, 73 if failure else 0, result.stderr)
                self.assertEqual(observed, stages[:stages.index(failure) + 1] if failure else stages)

                backups = list(env_file.parent.glob("*.pre-restore.*"))
                if failure == "schema":
                    self.assertEqual(backups, [])
                    self.assertEqual(env_file.read_text(), original)
                else:
                    self.assertEqual(len(backups), 1)
                    self.assertEqual(backups[0].read_text(), original)
                    rotated_jwt, kept = env_file.read_text().split("\n", 1)
                    self.assertRegex(rotated_jwt, r"^JWT_SECRET=[0-9a-f]{64}$")
                    self.assertEqual(kept, original.split("\n", 1)[1])


if __name__ == "__main__":
    unittest.main()
