# Durable protocol invariants

A competing claim preserves a live final import lease. World commits advance
the clock and journal together. A summary window permits at most one logical
call. Restore starts service only after the decision gate and account replay.

Lean checks these properties over arbitrary finite traces. The concrete
schedules show that important paths can make progress under the stated
conditions. The [bounded TLC models](../model-check) still enumerate concrete
histories. Run both checks when you change the related protocol.

This guide owns the import, world turn, summary, and restore family.
Use neighboring guides for other families and their source sync revisions.

Run this command from the repository root with the pinned
[Lean toolchain](./lean-toolchain) on your path.

```bash
bash tools/lean/check.sh
```

The check uses one worker and treats Lean warnings as errors. Each file
depends on Lean's bundled libraries and checks independently. The executable
examples use kernel decision procedures.

## Import leases

[Import.lean](./Import.lean) checks the attempt fence. Only the current
attempt can renew, advance, fail, or publish.
Publication sets the completed stage, completed job, and ready flag together.
Every later modeled action preserves the published state. The concrete
traces reach completion after takeover and exhaustion after both lease expiry
and explicit failure.

The owner is [NovelPgRepository](../../services/novel-service/src/infrastructure/persistence/novel_pg_repo.rs).
`claim_import` increments the attempt at its conditional write.
`mark_import_budget_exhausted` is a separate conditional write after a missed
claim. `replace_import_chapters`, `record_import_enrichment`, `renew_import`,
`fail_import`, and `complete_import` correspond to the fenced writes. Lease
expiry changes eligibility as time passes. An expired token can still write
while it owns the in-progress job. Enrichment in either the chapters or
enriched stage makes that lease live again. Chapter replacement in the
chapters stage preserves the modeled fields. The model fixes the job and
owner and assumes the content validation outside the modeled guards succeeds.
It uses natural attempt numbers within the implementation's integer range.

With the disposable migrated PostgreSQL fixture from
[Contributing](../../CONTRIBUTING.md#backend), run the claim ceiling test.
Removing the live-lease exclusion from the exhaustion statement causes it to
fail at the competing claim assertion.

```bash
cargo test --locked -p integration-tests --test repository_contracts import_claims_are_capped_and_terminate_with_budget_exhausted -- --exact
```

The ceiling test runs all 16 combinations of expiry or explicit failure on
the first two attempts and four final outcomes. Given the same expired last
attempt, `final_expiry_order` distinguishes renewal before a claim and its
separate exhaustion write from renewal after those writes. Renewing first
leaves the token live. Exhaustion first makes the job fixed under every
modeled action, as `exhaustion_terminal` proves. The concrete Lean witness
renews an expired final token before the contender and preserves it.
The test controls the ordering with SQL expiry and completed calls.

The same suite's `durable_import_claim_is_recoverable_and_attempt_fenced`
checks recovery with a superseded token. See [Import.tla](../model-check/Import.tla).

### Canon checkpoint recovery

The checkpoint model was checked against source revision
`635e30654623ba9bab3f8f4adbdd750e6e47c808`.
[Complete Canon](../../services/novel-service/src/application/handlers/mod.rs)
looks up and revalidates chunk and grouping checkpoints before dispatch.
[The checkpoint repository](../../services/novel-service/src/infrastructure/persistence/canon_story_model_pg_repo.rs)
matches the novel, model, prompt, chapter, chunk and source. Its
`save_import_checkpoint` locks the in-progress job at the requested
attempt and enriched stage, writes the replacement and commits.

In `Import.lean`, a key denotes an accepted matching checkpoint for
one novel and a fixed workload before publication. Keys abstract matching
and validation. Expiry alone leaves the current token eligible to save.
Takeover increments the attempt and fences it. After a successful commit,
any modeled sequence of requests, losses, claims and saves adds no
dispatch for that key. A missing key permits a new dispatch, as the
dispatch-before-commit loss example shows.

[#1012](https://github.com/Wisdoverse/novelworld/issues/1012) owns the
separate worker-process replay and its four retained-checkpoint cases.
The model excludes deletion, changed inputs, scheduling, transport and
provider behavior.

## World turns and pending projection recovery

[WorldTurn.lean](./WorldTurn.lean) keeps separate journal and world clock
fields. A rejected completion and an exact replay preserve both fields and
the grant count.
A live, expired, or projection-pending slot blocks source admission.
A permanent fact retry for the same key preserves the one fact already
written. The recovery law applies to any pending entry with a committed fact
and missing acknowledgement. The eligible write, acknowledgement, and save
sequence preserves the facts, journal, clock, and grants, then releases the
slot. A missing fact cannot produce an acknowledgement, and a pending slot
without acknowledgement cannot finish as saved. If a later visibility check
fails, the projection can end as skipped with the committed fact still in
storage.

[PgWorldTurnRepository](../../services/narrative-service/src/infrastructure/persistence/pg_world_turn_repo.rs)
owns `begin_turn`, `renew_turn`, `complete_turn`, `fail_turn`, and
`finish_memory_projection`. `begin_turn` checks completed keys before it
compares current source coordinates. A successful begin supersedes an expired
reservation for a different key. The owner of source admission is
[`extend_world_source`](../../services/narrative-service/src/infrastructure/persistence/pg_world_state_repo.rs).
The model assumes a single reader and novel, explicit source coordinates,
consistent choice projection, and atomic decisions under the shared
world-state lock. It starts at the initial clock with no legacy rows. Its
journal stores the newest entry first.

[#1151](https://github.com/Wisdoverse/novelworld/issues/1151) moves the result
JSON out of the local row in `completed_result`. Exact replay checks the
claim before taking the value. Recovery already has a selected row and
retains its ID for error logging. `completed_result_is_single_use` gives
the same first result or error as decoding the original payload, preserves
all other row fields, and reports a missing result on a second use.
`ineligible_keeps_completed_result` preserves the untouched row. These laws
assume the same deterministic decoder and validators, with the payload and
the untouched metadata as their only inputs. A fresh database read has its
own payload. PostgreSQL replay and recovery tests check the implementation.

The ordered writer proofs start with an idle chapter-two entry and a fresh
turn key at an arbitrary clock. An absent source projects to chapter two in
this fixture. It matches the original entry and becomes stale after extension
to chapter three. This projection covers those two contexts. An explicit
chapter-three claim at the current clock can acquire after admission. The
database test holds the authority row until both writers queue, then checks
both committed relations, the source marker, and the unchanged turn clock.
The controlled orders leave application visibility and scheduling outside
the model.

```bash
cargo test --locked -p integration-tests --test repository_contracts world_source_deterministic_database_queue_proves_both_admission_reservation_orders -- --exact
```


The `scoped_run` law projects any routed action sequence to one reader and
novel and preserves the order of its local decisions. It assumes distinct
reader and novel pairs map to distinct keys and each step acts atomically on
one local state. The journal and confirmation selection checks are separate
repository tests at `84e2c7f2bc565c29fe09c27b281d01f4ca3094bb`. The law
does not establish PostgreSQL isolation, scheduling or liveness.

```sh
cargo test --locked -p integration-tests --test repository_contracts world_turn_generated_journals_rebuild_each_reader_state
cargo test --locked -p integration-tests --test repository_contracts world_turn_confirmation_is_scoped_read_only_and_tracks_reclaims
```

[`project_journey_memory` and `reconcile_pending_memory_projections_once`](../../services/narrative-service/src/application/handlers/mod.rs)
use the committed turn to recover pending memory. The fact write follows
[`save_permanent_memory`](../../services/agent-service/src/domain/services/memory_manager.rs)
and [`insert_if_absent`](../../services/agent-service/src/infrastructure/persistence/pg_memory_repo.rs).
The model fixes the character and abstracts the validated witness evidence
and role check at each attempt to Boolean values. It assumes the same
deterministic fact identity at each retry. Embedding and fact payload matching
are outside this proof. See [SPEC §6.2.4](../../SPEC.md#624-permanent-layer).

After any finite trace from the initial state, the outstanding request's
source equals the world's current source. Expiry leaves the SQL row in
`in_progress`. Reclaim or supersession replaces the expired owner in one
transaction. The slot opens after a fenced failure or after the pending
projection is saved or skipped. Historical journal entries retain the source
at which they were committed.

The repository checks exercise fresh adjacent source commands against live,
expired, and pending turns, then replay an accepted receipt after release.
The shared row lock and the extension's statement timeout are transaction
local. The timeout tests compare the same session's inherited settings after
rollback and successful retry. The proof abstracts the PostgreSQL transaction,
lease clock, and acknowledgement boundaries. The test outcomes establish
SQLSTATE and durable state under the fixture conditions.

```bash
cargo test --locked -p integration-tests --test repository_contracts world_source_busy_preserves_outstanding_turn_authority -- --exact
cargo test --locked -p integration-tests --test repository_contracts row_lock_wait_is_bounded_and_writes_nothing
```

The scan proof models `rotate_pending_memory_projections` as rotation of the
selected prefix to the tail. It proves that after each earlier row rotates,
the target reaches the front. That statement assumes a fixed finite queue of
unlocked rows and scan writes that order the updated rows after the unselected
ones. Concurrent inserts, lock starvation, and timestamp ties can change that
order. The proof does not establish a wall-clock recovery bound.

Run these against the disposable PostgreSQL fixture. Removing the
projection-pending admission guard admits a new key too early. Removing
rotation can keep the next row behind the unresolved batch.

```bash
cargo test --locked -p integration-tests --test repository_contracts world_turn_pending_projection_blocks_only_new_keys_until_terminal -- --exact
cargo test --locked -p integration-tests --test repository_contracts pending_projection_scan_rotates_past_an_unresolved_batch -- --exact
cargo test --locked -p integration-tests --test repository_contracts world_source_deterministic_database_queue_proves_both_admission_reservation_orders -- --exact
```

The Narrative handler test checks that recovery reuses the committed turn
after the Agent response becomes available. It exercises the projection
path without replaying the turn.

```bash
cargo test --locked -p narrative-service --lib toctou_tests::pending_projection_recovers_after_agent_returns_without_replaying_the_turn -- --exact
```

The repository suite also checks `world_turn_completed_key_replays_and_cannot_commit_twice`.
See [WorldTurn.tla](../model-check/WorldTurn.tla) and
[SPEC §7.6](../../SPEC.md#76-canonical-mainline-and-open-world-evolution).

## Summary dispatch

[Summary.lean](./Summary.lean) follows the enrolled window throughout
recovery. An expired claim can reopen before dispatch. An uncertain dispatch
can change the row to unknown without permitting another claim. A worker
that received its dispatch acknowledgement can still make its one call after
the sweep. It cannot then save over the unknown outcome. A lost save
acknowledgement leaves the committed Mid fact available.

[PgSummaryRepository](../../services/agent-service/src/infrastructure/persistence/pg_summary_repo.rs)
owns `due_windows`, `claim_window`, `defer_window`,
`start_summary_dispatch`, `finish_summary`, and `fail_summary`.
[`recover_summary_windows`](../../services/agent-service/src/application/handlers/summary_recovery.rs)
receives the dispatch acknowledgement before invoking the logical call.
Expiration models the database lease check. The model fixes the enrolled
source identity and Mid ID. Successful writes assume valid payloads and
eligibility checks. Transport retries, provider execution, and scheduling
among windows are outside the model.

Each claimed but unsent round returns to pending by expiring and sweeping
the claim or deferring it. `unsent_releases_preserve_enrollment` preserves
the window and Mid ID and advances the attempt once per round with zero
dispatch marks, calls, and writes. The at-most-one call bound applies to
any suffix. The model omits the database lease and retry timestamps.
The PostgreSQL test makes only the claimed lease, dispatched lease, or
pending retry due, then observes the real worker and its recording summarizer.

Removing the exclusion for a swept dispatch permits another claim. The
repository suite covers lost acknowledgements and both sweep paths.

```bash
cargo test --locked -p integration-tests --test repository_contracts summary_worker_lost_ack_never_creates_a_second_logical_call -- --exact
cargo test --locked -p integration-tests --test repository_contracts summary_windows_recover_unsent_sources_and_fence_terminal_outcomes -- --exact
```

See [Summary.tla](../model-check/Summary.tla).

## Erasure replay and restore gate

[ErasureRestore.lean](./ErasureRestore.lean) checks that two account
replays against the same journal leave the same visible rows as one.
Serving requires a successful decision gate and replay against the restored
journal. A served user is in the dump, absent from its journal and the
verified sidecar, absent from live records if the present lineage tokens
match, and without an erase decision. Equal present lineage tokens permit continuation. Otherwise the
decision file must name each uncovered dump account exactly once, including
an empty file when no accounts need a decision.

[restore.sh](../../infra/backup/restore.sh) preflights quiescence, collects
verified sources, validates decisions, loads the dump with fresh lineage,
then imports and replays erasures. The enclosing operator restarts services
after the script succeeds. The model treats clear and load separately so
retry sees the actual lineage at interruption. A loaded database has its
new token and dump parent together.
[Migration 0016](../../infra/postgres/migrations/0016_erasure_records.sql)
implements the account replay. The loaded dump and the verified union both
supply dump journal entries. The model uses list membership for this union,
so duplicate entries have no effect on replay. The serving law concerns
restored data. Actual process quiescence through replay is an assumption,
along with verified non-conflicting sources, ordered window timestamps,
and the required file identity and admin checks. Subject membership
represents user rows only in the retry model.

The exact erase-field model assumes Bash has consumed the optional
line-ending LF and removed the literal `erase ` prefix while preserving
all other characters. It assumes the shell's account check recognizes the
same ASCII grammar. It checks the lowercase hexadecimal UUID shape
without imposing version or variant bits. It proves that a valid field
fits unchanged and that any nonempty suffix makes it invalid. The
truncation witness shows how the current shell behavior can ignore an
extra field or trailing space. The shell fixture separately checks the
case with no final newline and the account and administrator gates.

The separate subject projection proves that appending any number of account
erasures leaves canonical-novel replay unchanged. A shared UUID alone cannot
cross subject types. An obsolete account retain list would remove a novel the
independent projection preserves. The shell decision-gate fixture in
`tests/e2e/restore_preflight_test.py` checks captured statements on synthetic
inputs. The model assumes the supplied canonical records are the facts
to replay. The list projection cannot establish that the facts are complete.

For a journaled novel, the model separates the keyed row's physical delete
from journal reconstruction. [Migration 0014](../../infra/postgres/migrations/0014_source_file_storage.sql)
queues a deleted row's retained key even with a prior replay stamp and advances
an existing due time only when it is later than the transaction clock. Migration
0016 keeps the source fact and any existing stamp. Reconstruction for a newly
stamped record preserves a conflicting due time. After replay and queue
consumption, any finite sequence of replays of that subject in the same
lineage preserves the journal and leaves the queue empty. The keyed row and
the journal use the same canonical `source-files/{owner}/{novel}` key. The
model assumes no intervening restoration or other writers to the subject or
queue.

The gate checks decision coverage. In the counterexample, a restore
replaces a database with an old dump and stops before importing the live
journal. Retry has no retained sidecar. A syntactically complete retain
decision for an erased account passes, and that account returns. The
visibility guarantee therefore also needs truthful decisions for uncovered
accounts. See [SPEC §12.4](../../SPEC.md#124-backup-restore-and-erasure-replay)
and [ErasureRestore.tla](../model-check/ErasureRestore.tla).

The PostgreSQL test checks real queue rows and journal timestamps across
restored rows, prior stamps and queue conflicts. The Python preflight test
checks the selected Compose context and the command prefix through each
migration failure with a Docker substitute. A final replay failure must
withhold the restore completion notice and start instruction. The evidence ends
at the migration results and script instruction. Object deletion, restoration
of a live deployment and the operator's restart require separate runtime evidence.

```bash
cargo test --locked -p integration-tests --test backup_restore erasure_replay_is_idempotent_and_requeues_each_source_key_once -- --exact
python3 tests/e2e/restore_preflight_test.py
```

## Source drift

The source sync revision is `bae8237b9ea3efa5495a095880d3beb74ee6f50a`.
Inspect changes to guard order, transaction boundaries, retry inputs, and
acknowledgement paths when this diff touches a covered owner.

```bash
git diff bae8237b9ea3efa5495a095880d3beb74ee6f50a -- \
  tools/model-check SPEC.md infra/backup/restore.sh infra/postgres/migrations/0016_erasure_records.sql \
  services/novel-service/src/infrastructure/persistence/novel_pg_repo.rs \
  services/narrative-service/src/infrastructure/persistence/pg_world_turn_repo.rs \
  services/narrative-service/src/infrastructure/persistence/pg_world_state_repo.rs \
  services/narrative-service/src/application/handlers/mod.rs \
  services/agent-service/src/infrastructure/persistence/pg_summary_repo.rs \
  services/agent-service/src/infrastructure/persistence/pg_memory_repo.rs \
  services/agent-service/src/domain/services/memory_manager.rs \
  services/agent-service/src/application/handlers/summary_recovery.rs
```

Update the proof and its source sync revision together after checking that
the correspondence still holds. Follow the [project skill](../../.agents/skills/novelworld-invariants/SKILL.md).

Lean checks the transition systems. The Rust, SQL, shell, and TLC checks
provide separate implementation and bounded evidence. The proof does not
certify deployed database behavior, provider timing, or operator decisions.
