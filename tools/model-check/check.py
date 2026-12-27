"""Check durable protocols and verify that each negative control has a trace."""

import argparse
import hashlib
import re
import subprocess
import tempfile
from pathlib import Path


MODELS = Path(__file__).resolve().parent
RELEASE = "https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar"
SHA256 = "936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88"

WITNESSES = {
    "WorldTurn": [
        "ReclaimedLostReceiptReplayed",
        "FactReplayedBeforeAck",
        "SkippedAfterLostFactAck",
        "SkippedWithEvidenceBeforeFact",
        "PreviousSourceReplayed",
        "NewSourceGranted",
    ],
    "Import": ["RecoveredImportPublished", "ExpiredFinalImportExhausted"],
    "ErasureRestore": [
        "EqualTokenContinuation",
        "SiblingTokenRequiresReview",
        "AbsentTokensRequireReview",
        "PrimaryJournalPreserved",
        "MixedDecisionsApplied",
        "EmptyUniverseStillRequiresFile",
        "EmptyDecisionFileAccepted",
        "MissingDecisionRefused",
        "CoveredDecisionRefused",
        "DuplicateDecisionRefused",
        "BeforeCommitRetryRequiresReview",
        "AfterCommitRetryRequiresReview",
        "RetryWithSidecar",
        "RetryWithoutSidecar",
        "RetryWithoutSidecarNeedsDecision",
        "RetryWithUncorroboratedRetain",
        "RepeatedReplay",
    ],
    "Summary": [
        "ReclaimedSaveWithLostAck",
        "UnknownAfterLostDispatchAckWithoutCall",
        "UnknownWithLateCallRejected",
    ],
}

# Each change must produce a counterexample for the named invariant.
MUTATIONS = {
    "WorldTurn": [
        ('ELSE IF Pending = {} THEN "granted"', 'ELSE IF TRUE THEN "granted"',
         "SingleAuthoritySlot"),
        ("request.source # source", "request.source > source", "SourceAuthority"),
        ("Live \\cup Expired \\cup Pending = {}", "Expired \\cup Pending = {}", "SourceAuthority"),
        ("Live \\cup Expired \\cup Pending = {}", "Live \\cup Pending = {}", "SourceAuthority"),
        ("Live \\cup Expired \\cup Pending = {}", "Live \\cup Expired = {}", "SourceAuthority"),
        ("worldTime' = worldTime + 1", "worldTime' = worldTime + 2",
         "ClockJournalAtomicity"),
        ("IF key \\in Live /\\ rows[key].attempt = attempt /\\ rows[key].request.turn",
         "IF key \\in Live /\\ rows[key].request.turn", "CompletionExercisedCurrentLease"),
        ("    /\\ Witnessed(key)\n", '    /\\ rows[key].request.fingerprint = "action-a"\n',
         "ProjectionFollowsDurableFact"),
    ],
    "Import": [
        ('FinalLeaseExhaustion == lease = "expired"', "FinalLeaseExhaustion == TRUE",
         "LiveFinalLeasePreserved"),
        ('CurrentOwner(token) == job = "in_progress" /\\ token = attempt',
         'CurrentOwner(token) == job = "in_progress"', "OwnerFence"),
    ],
    "ErasureRestore": [
        ("!.collected = dump.records \\cup sidecar", "!.collected = dump.records",
         "VisibilityMatchesAttempt"),
        ("DecisionSubjects(file) = (dump.rows \\ a.collected)",
         "DecisionSubjects(file) \\subseteq (dump.rows \\ a.collected)",
         "ExactDecisionCoverage"),
        ("ELSE /\\ file.present", "ELSE /\\ (file.present \\/ dump.rows \\subseteq a.collected)",
         "DecisionFileRequired"),
        ('StartServices ==\n    /\\ phase = "replayed"',
         'StartServices ==\n    /\\ phase = "loaded"', "ServiceFollowsReplay"),
        ('/\\ phase = "collected"\n    /\\ ~writersStopped',
         '/\\ phase = "collected"\n    /\\ TRUE', "QuiescencePreservesErasure"),
        ("!.rows = @ \\ db.records", "!.rows = IF a.replays = 0 THEN @ \\ db.records ELSE dump.rows",
         "ReplayIdempotent"),
        ("token |-> number + 2, parent |-> dump.token",
         "token |-> dump.token, parent |-> dump.token", "AtomicLoad"),
    ],
    "Summary": [
        ("row' = [row EXCEPT !.phase = \"unknown\", !.failure = \"dispatch_unknown\"]",
         "row' = [row EXCEPT !.phase = \"pending\"]", "AtMostOneLogicalCall"),
        ("input = EnrolledInput /\\ target = EnrolledMidId", "input = EnrolledInput",
         "SavedMidMatchesEnrollmentAndFence"),
    ],
}


def check(jar, model, source, config, *, witness=None, violation=None):
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        (work / f"{model}.tla").write_text(source, encoding="utf-8")
        module = model
        if witness:
            module = "Probe"
            violation = f"Never{witness}"
            (work / "Probe.tla").write_text(
                f"---- MODULE Probe ----\nEXTENDS {model}\n"
                f"{violation} == ~{witness}\n====\n", encoding="utf-8"
            )
            config += f"\nINVARIANT {violation}\n"
        (work / f"{module}.cfg").write_text(config, encoding="utf-8")
        result = subprocess.run(
            ["java", "-XX:+UseParallelGC", "-Xmx512m", "-cp", str(jar), "tlc2.TLC",
             "-workers", "1", "-fp", "0", "-seed", "1", module],
            cwd=work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=360,
        )
    output = result.stdout
    if violation:
        states = re.findall(r"^State \d+: <", output, re.MULTILINE)
        passed = (
            result.returncode == 12
            and f"Error: Invariant {violation} is violated." in output
            and "Error: The behavior up to this point is:" in output
            and len(states) >= 2
        )
        outcome = f"reached {witness}" if witness else f"violated {violation}"
        message = f"{outcome} in {len(states)} states"
    else:
        counts = re.search(r"[\d,]+ distinct states found, 0 states left on queue", output)
        passed = (
            result.returncode == 0
            and "Model checking completed. No error has been found." in output
            and counts is not None
        )
        message = counts.group() if counts else "incomplete search"
    if not passed:
        raise SystemExit(f"{model}: expected {violation or 'an exhaustive pass'}\n{output}")
    print(f"{model}: {message}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("jar", type=Path, nargs="?", help="use a local copy of the pinned TLC jar")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        if args.jar:
            jar = args.jar.resolve()
        else:
            jar = Path(directory) / "tla2tools.jar"
            subprocess.run(
                ["curl", "--fail", "--location", "--silent", "--show-error", "--connect-timeout",
                 "10", "--max-time", "60", "--retry", "2", "--retry-max-time", "120",
                 "--output", str(jar), RELEASE],
                check=True, timeout=190,
            )
        if hashlib.sha256(jar.read_bytes()).hexdigest() != SHA256:
            raise SystemExit("The TLC jar does not match the pinned SHA-256.")
        for model, witnesses in WITNESSES.items():
            source = (MODELS / f"{model}.tla").read_text(encoding="utf-8")
            config = (MODELS / f"{model}.cfg").read_text(encoding="utf-8")
            check(jar, model, source, config)
            for witness in witnesses:
                check(jar, model, source, config, witness=witness)
            for before, after, invariant in MUTATIONS[model]:
                if source.count(before) != 1:
                    raise SystemExit(f"{model}: expected one mutation site for {invariant}")
                check(jar, model, source.replace(before, after), config, violation=invariant)


if __name__ == "__main__":
    main()
