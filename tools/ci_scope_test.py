#!/usr/bin/env python3
import io
import json
import os
import subprocess
import sys
import tempfile
import textwrap
from contextlib import chdir, contextmanager, redirect_stdout
from pathlib import Path
from unittest.mock import patch
try:
    import ci_scope as scope
except ModuleNotFoundError:
    import tools.ci_scope as scope
ALL = {"backend", "frontend", "desktop", "integration", "runtime", "launchers", "lean"}
JOBS = (
    "changes", "unix-launcher", "windows-launcher", "desktop-contract",
    "backend", "frontend", "frontend-a11y-browser", "integration", "runtime",
)

@contextmanager
def repo():
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)

        def git(*args):
            return subprocess.run(["git", *args], cwd=root, check=True,
                                  capture_output=True, text=True)

        git("init", "-q")
        git("config", "user.email", "ci-scope-test@example.invalid")
        git("config", "user.name", "CI Scope Test")
        yield root, git

def commit(git, message):
    git("add", "--all")
    git("commit", "-qm", message)
    return git("rev-parse", "HEAD").stdout.strip()

def test_scopes():
    cases = [
        (["README.md", "docs/PRODUCT_CONTRACT.md"], set()),
        (["services/novel-service/src/lib.rs"], {"backend", "integration", "runtime"}),
        (["frontend/src/app.tsx"], {"frontend", "desktop", "runtime"}),
        (["infra/postgres/migrations/0001.sql"], {"backend", "integration", "desktop", "runtime"}),
        (["tools/model-check/WorldTurn.tla", "tools/model-check/check.py"], {"backend"}),
        (["tools/lean/Import.lean"], {"lean"}),
        ([".agents/skills/novelworld-invariants/SKILL.md"], {"lean"}),
        ([".agents/skills/neighbor/SKILL.md"], ALL),
        (["tools/lean/Import.lean", "services/a.rs", "frontend/src/app.tsx"],
         {"lean", "backend", "integration", "runtime", "frontend", "desktop"}),
        (["start.ps1"], {"launchers"}),
        (["unknown/new-file.txt"], ALL),
        ([".github/workflows/ci.yml"], ALL),
        (["services/a.rs", "frontend/src/app.tsx", "docs/README.md"],
         {"backend", "integration", "runtime", "frontend", "desktop"}),
    ]
    for paths, expected in cases:
        assert scope.select_scopes(paths) == expected, (paths, scope.select_scopes(paths))

def test_pr_push_rename_and_history():
    with repo() as (root, git), chdir(root):
        (root / "README.md").write_text("initial\n")
        initial = commit(git, "initial")
        git("branch", "base")
        git("switch", "base")
        (root / "docs").mkdir()
        (root / "docs" / "base-only.md").write_text("base\n")
        base = commit(git, "base-only change")
        git("switch", "-c", "feature", initial)
        (root / "services" / "novel-service").mkdir(parents=True)
        (root / "services" / "novel-service" / "lib.rs").write_text("backend\n")
        commit(git, "service change")
        (root / "docs").mkdir()
        (root / "docs" / "guide.md").write_text("docs\n")
        head = commit(git, "docs change")
        paths = scope.changed_paths({"pull_request": {
            "base": {"sha": base}, "head": {"sha": head},
        }}, "pull_request")
        assert set(paths or []) == {"services/novel-service/lib.rs", "docs/guide.md"}
    with repo() as (root, git), chdir(root):
        (root / "README.md").write_text("base\n")
        before = commit(git, "base")
        (root / "frontend" / "src").mkdir(parents=True)
        (root / "frontend" / "src" / "App.tsx").write_text("frontend\n")
        after = commit(git, "frontend change")
        first = {"before": before, "after": after, "ref": "refs/heads/main"}
        assert scope.changed_paths(first, "push") == ["frontend/src/App.tsx"]
        (root / "tools" / "lean").mkdir(parents=True)
        (root / "tools" / "lean" / "Import.lean").write_text("proof\n")
        later = commit(git, "proof change")
        second = {"before": after, "after": later, "ref": first["ref"]}
        assert scope.changed_paths(second, "push") == ["tools/lean/Import.lean"]
        assert output_for(first, "push") == outputs({"frontend", "desktop", "runtime"})
        assert output_for(second, "push") == outputs({"lean"})
    with repo() as (root, git), chdir(root):
        (root / "services").mkdir()
        (root / "services" / "legacy.rs").write_text("legacy\n")
        (root / "tools" / "lean").mkdir(parents=True)
        (root / "tools" / "lean" / "Old.lean").write_text("proof\n")
        (root / "infra" / "postgres").mkdir(parents=True)
        (root / "infra" / "postgres" / "old.sql").write_text("old\n")
        before = commit(git, "base")
        (root / "frontend" / "src").mkdir(parents=True)
        (root / "services" / "legacy.rs").rename(root / "frontend" / "src" / "moved.ts")
        (root / "tools" / "lean" / "Old.lean").rename(root / "frontend" / "src" / "moved-proof.ts")
        (root / "infra" / "postgres" / "old.sql").unlink()
        after = commit(git, "rename and delete")
        event = {"before": before, "after": after, "ref": "refs/heads/main"}
        assert set(scope.changed_paths(event, "push") or []) == {
            "services/legacy.rs", "frontend/src/moved.ts", "infra/postgres/old.sql",
            "tools/lean/Old.lean", "frontend/src/moved-proof.ts",
        }
        assert output_for(event, "push") == outputs(
            {"lean", "backend", "frontend", "desktop", "integration", "runtime"}
        )
    with repo() as (root, git), chdir(root):
        (root / "README.md").write_text("initial\n")
        after = commit(git, "initial")
        missing = {"pull_request": {"base": {"sha": "f" * 40}, "head": {"sha": after}}}
        assert scope.changed_paths(missing, "pull_request") is None
        assert output_for(missing, "pull_request") == outputs(ALL)
        assert scope.changed_paths(
            {"before": "0" * 40, "after": after, "ref": "refs/heads/main"}, "push"
        ) is None
    for event_name, event in (
        ("workflow_dispatch", {}), ("workflow_call", {}),
        ("push", {"ref": "refs/tags/v1.2.3", "before": "1" * 40, "after": "2" * 40}),
    ):
        assert scope.changed_paths(event, event_name) is None

def output_for(event, event_name, full="false"):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        event_path, output_path = root / "event.json", root / "output"
        event_path.write_text(json.dumps(event))
        env = {
            "GITHUB_EVENT_PATH": str(event_path), "GITHUB_EVENT_NAME": event_name,
            "GITHUB_OUTPUT": str(output_path), "CI_FULL": full,
        }
        with patch.dict(os.environ, env, clear=False):
            with redirect_stdout(io.StringIO()):
                scope.main()
        return dict(line.split("=", 1) for line in output_path.read_text().splitlines())

def test_workflow_concurrency():
    workflow = Path(__file__).resolve().parents[1] / ".github" / "workflows" / "ci.yml"
    block = workflow.read_text().split("\nconcurrency:\n", 1)[1].split("\n\n", 1)[0]
    group = (
        "  group: ci-${{ github.event_name }}-${{ github.event_name == 'push' "
        "&& github.ref_type == 'branch' && github.run_id "
        "|| github.event.pull_request.number || github.ref }}"
    )
    assert group in block.splitlines(), ("branch push CI must use the run ID", block)
    assert "  cancel-in-progress: true" in block.splitlines()

def gate_script():
    workflow = Path(__file__).parents[1] / ".github" / "workflows" / "ci.yml"
    source = workflow.read_text().split("\n  required:\n", 1)[1]
    return textwrap.dedent(source.split("          python3 - <<'PY'\n", 1)[1].split("\n          PY\n", 1)[0])

def gate(results):
    env = os.environ | {"RESULTS": json.dumps(results)}
    return subprocess.run([sys.executable, "-c", gate_script()], env=env,
                          capture_output=True, text=True)

def outputs(selected):
    return {name: str(name in selected).lower() for name in ALL}

def test_lean_policy_outputs():
    with repo() as (root, git), chdir(root):
        (root / "README.md").write_text("base\n")
        base = commit(git, "base")
        (root / "README.md").write_text("docs\n")
        docs = commit(git, "docs")
        push = {"before": base, "after": docs, "ref": "refs/heads/main"}
        pr = {"pull_request": {"base": {"sha": base}, "head": {"sha": docs}}}
        assert output_for(pr, "pull_request") == outputs(set())
        assert output_for(push, "push", "true") == outputs(ALL)
        assert output_for(pr, "pull_request", "true") == outputs(ALL)

        (root / "tools" / "lean").mkdir(parents=True)
        proof = root / "tools" / "lean" / "Import.lean"
        proof.write_text("proof\n")
        lean = commit(git, "proof")
        pr = {"pull_request": {"base": {"sha": docs}, "head": {"sha": lean}}}
        assert output_for(pr, "pull_request") == outputs({"lean"})

        proof.write_text("updated proof\n")
        for path in ("services/a.rs", "frontend/src/app.tsx"):
            (root / path).parent.mkdir(parents=True)
            (root / path).write_text("source\n")
        mixed = commit(git, "mixed frontend, backend and proof")
        push = {"before": lean, "after": mixed, "ref": "refs/heads/main"}
        assert output_for(push, "push") == outputs(
            {"lean", "backend", "integration", "runtime", "frontend", "desktop"}
        )

        neighbor = root / ".agents" / "skills" / "neighbor" / "SKILL.md"
        neighbor.parent.mkdir(parents=True)
        neighbor.write_text("unknown skill\n")
        unknown = commit(git, "unknown skill")
        push = {"before": mixed, "after": unknown, "ref": "refs/heads/main"}
        assert output_for(push, "push") == outputs(ALL)

    assert output_for({}, "workflow_dispatch") == outputs(ALL)

def test_outputs_and_gate():
    for name in JOBS:
        for result in ("failure", "cancelled"):
            statuses = {job: {"result": "success"} for job in JOBS}
            statuses[name] = {"result": result}
            failed = gate(statuses)
            assert failed.returncode, (name, result)
    statuses = {job: {"result": "success"} for job in JOBS}
    statuses["frontend"] = {"result": "skipped"}
    statuses["integration"] = {"result": "skipped"}
    assert gate(statuses).returncode == 0

if __name__ == "__main__":
    test_scopes()
    test_pr_push_rename_and_history()
    test_workflow_concurrency()
    test_lean_policy_outputs()
    test_outputs_and_gate()
    print("ci_scope self-check: OK")
