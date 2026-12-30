# Contributing to NovelWorld

NovelWorld accepts focused changes that preserve its product, architecture,
security, and evidence contracts. Read the [documentation index](./docs/README.md)
and [agent instructions](./AGENTS.md) before changing behavior.

## Before you start

- Search existing issues and pull requests before opening new work.
- Roadmap work starts from one approved roadmap issue and must preserve its
  scope, non-goals, invariants, acceptance evidence, dependencies, and rollback.
- Report vulnerabilities through the private process in
  [SECURITY.md](./SECURITY.md), never a public issue.
- Keep one independently mergeable outcome per pull request.

Write identifiers, comments, configuration, contributor documentation, and
default interface copy in English. Keep the English and Simplified Chinese UI
catalogs complete, including accessible labels and local errors. Preserve
Chinese documentation, literary and parser fixtures, and immutable versioned
provider registrations. Interface language does not change source text or the
language of generated content.

## Development setup

Use current stable Rust, Node.js 26, pnpm, Docker, and Docker Compose.
The locked Rust dependencies require version 1.94.1 or newer.

```bash
git clone https://github.com/<you>/novelworld.git
cd novelworld
docker compose up -d postgres
cargo build --workspace
cd frontend
pnpm install --frozen-lockfile
pnpm dev
```

Copy `.env.example` to `.env` when running individual services locally and
preseed valid PostgreSQL values plus `BOOTSTRAP_L0_COMPLETE=true`. The root
server launchers perform that L0 guide for interactive installs. Never commit
the resulting secrets or provider credentials.

## Change workflow

1. Create a short-lived branch from current `main`.
2. State the problem and acceptance evidence before implementation.
3. Make the smallest change that satisfies the accepted outcome.
4. Add tests at the lowest layer that proves the behavior; add integration or
   browser coverage when the contract crosses a process or user journey.
5. Update affected contracts, runbooks, and threat boundaries in the same
   commit series.
6. Run the relevant local gates, open a pull request, and respond to review with
   new evidence rather than unsupported claims.

### Small-team review

For routine changes, use one non-author agent review of the final diff and its evidence.
One reviewer may cover correctness, security, accessibility, and operational risks.
Use the issue or pull-request body as the plan and review record.
Run affected tests and required CI before merging.
Add a separate plan review for changes to service or trust boundaries, data ownership, migrations, deletion, restore, or release controls.
Paid Diagnostics keep their registered plan-review and authorization rules.
Add another reviewer only when the first cannot assess a material risk.
Agents may execute browser journeys, recovery drills, and evidence checks. Report what they actually tested.
Human decisions remain necessary for legal obligations and actions that require explicit operator authority.
Formal policies that require direct human observations still require those observations.
Keep missing human evidence unverified. Agent review alone does not prove live runtime or provider behavior.

### Work authorization, stopping, and cleanup

Inspect the implementation, callers, contract, and current issue or pull request before editing.
Prefer the smallest root-cause change. Reuse existing code and checks.
Proceed directly with routine scoped work.
Within scope, routine work needs no step-by-step approval.
Allowed work includes the following:

- reading files and making reversible edits
- creating branches and worktrees
- running disposable local tests
- formatting files and running affected checks
- commits, pull requests, and review fixes
- proven-safe post-merge branch and worktree cleanup

For complex work, state the deliverable, evidence entrypoints, allowed actions, and stopping condition.
A paid provider run requires explicit authorization for its exact reviewed registration.
Public deployment, credential disclosure, account funding, and destructive or unrecoverable actions require explicit authority.
A frozen or consumed Diagnostic is terminal.
Do not rerun it.
Do not rewrite its evidence.
Do not refill its budget.
Do not change its thresholds to hide a result.
Preserve unrelated working-tree changes.
Before cleanup, prove merge or patch equivalence, branch and worktree ownership, and the absence of open dependencies.
Complete the requested outcome.
Run affected checks.
Inspect their results.
Fix failures caused by the change.
Repeat affected checks.
Follow [small-team review](#small-team-review). Keep required CI blocking.
Stop when acceptance evidence is met or a concrete external blocker prevents progress.
Report evidence classes separately. State skipped or unavailable evidence.

### Roadmap and GitHub records

The Roadmap owns direction, invariants, horizon order, and exit criteria.
The GitHub Project owns live status, horizon, and priority.
Each roadmap issue represents one independently mergeable outcome.
Add active roadmap issues and pull requests to the Project. Keep their fields current.
Link each roadmap pull request with `Closes #<issue>`.
After acceptance evidence exists, the final commit reaches `main`, and required CI passes, set the Project item to `Done`.
Then close the issue.
A structural child may close while its live-evidence parent stays open.
Use the issue body and Project fields as the current execution record. Replace superseded status in place.
Default to zero status comments. Do not comment on plans, progress, pending CI, or facts already in linked records.
An immutable comment is only for a consumed external/provider execution or a human decision that the issue body and fields cannot represent.
Add one concise immutable comment for that event or decision.
Before deleting an obsolete comment, preserve unique audit and no-rerun evidence.
Before deletion, migrate inbound links.

The [historical repair index](https://github.com/Wisdoverse/novelworld/issues/847)
pins 605 non-merge commits. [#1022](https://github.com/Wisdoverse/novelworld/issues/1022)
rebuilds that inventory and reviews the 379 records outside the earlier lists.
[#992](https://github.com/Wisdoverse/novelworld/issues/992) and
[#1000](https://github.com/Wisdoverse/novelworld/issues/1000) cover 150 questions.
Of the 184 lowercase fix subjects in [#1010](https://github.com/Wisdoverse/novelworld/issues/1010),
137 overlap those questions. [#1018](https://github.com/Wisdoverse/novelworld/issues/1018)
adds 29 distinct corrective records. Counts refer to revisions.
[#1193](https://github.com/Wisdoverse/novelworld/issues/1193) extends four
examples from #1018 with bounded generated checks and controlled browser schedules.

Record new evidence in the owning issue. Preserve the original commit and its
parent. Name the predicate and its witness. Record the evidence class, bounds,
and a counterexample or negative control. Keep mixed items open until each
predicate has evidence.

During the current private rapid-iteration phase,
[human acceptance is not required](./docs/QUALIFICATION_POLICY.md#rapid-iteration-acceptance).
Follow [small-team review](#small-team-review) and all affected automated/required
CI gates. A focused change needs no additional human sign-off.
This applies throughout the active roadmap goal, including agent-adjudicated
new revisions and bounded Diagnostics under the linked policy's pre-call
identity, budget and evidence controls.
Keep unperformed human checks unverified, and do not label iteration delivery
as formal release qualification or authorization to rerun a frozen model.

Use an [architecture decision record](./docs/adr/0000-template.md) when changing
a service boundary, data ownership, trust boundary, public contract,
consistency model, availability target, or irreversible dependency. Routine
implementation choices stay in the pull request.

## Engineering constraints

Backend changes must preserve the private `single-node-v1` Cloud Native, DDD,
and microservice contract:

- Domain layers do not import application, infrastructure, interface, or
  concrete adapter types. Application code depends on ports, not adapters.
- External systems are reached through domain ports and infrastructure
  adapters.
- Services communicate over HTTP adapters and runtime packages do not depend
  on one another. Runtime SQL is checked against the versioned relation-owner
  manifest.
- Authoritative facts are externalized; process-local state is disposable
  cache/projection/admission only. Each runtime keeps external configuration,
  separate liveness/readiness, JSON tracing, metrics, and graceful signals.
- New or changed dependency calls define their deadline and retry behavior;
  existing unqualified timeout/drain paths are gaps, not reusable defaults.
- SQL uses parameterized bindings; LLM calls use the shared bounded retry
  contract.

`cargo run --locked -p architecture-check -- check` scans the reachable module
graph of all five runtime packages. Production modules and tests nested inside
a DDD layer are checked for layer and SQL violations. Root `cfg(test)`
composition modules are still SQL-scanned but have no DDD layer assignment;
runtime-hook evidence must come from reachable non-test code. The gate blocks
layer inversions, unreviewed domain/application crates and local helpers,
concrete adapter leakage, reviewed non-HTTP/raw transport patterns,
unanalyzable SQL, owner violations, relation/routine inventory drift, cross-owner
view/routine/trigger dependencies, undeclared cross-owner foreign keys, and
missing static runtime hooks. Existing shared-schema debt is exact and visible,
not a general allowlist; adding declared debt is a versioned policy change that
must be justified in review.

The Rust checker applies its unsafe and foreign ABI rule when collecting
facts for Domain, Application, and Interface. The self-test exercises
syntax and diagnostics. It does not execute the checked code.

Nine existing migrations contain executable `DO` bodies that the conservative
parser intentionally does not interpret. Each is an exact normalized full-file
hash debt; any edit reopens the blocker. New or changed migrations must pass the
strict statement, ownership, view, routine, trigger, and foreign-key audit.
Migration 0002 is strictly scanned and is not part of that hash-debt count.
The unchanged 0031 and 0033 migrations have two additional exact-file debts
because later migrations replace their historical series trigger functions.
The new 0034 definition remains strictly audited against `init.sql`.

Frontend changes must preserve Feature-Sliced Design:

```text
app -> pages -> widgets -> features -> entities -> shared
```

`pages`, `widgets`, `features`, and `entities` are sliced layers. Imports only
point downward, and an import into one of those slices must address its root
`index.ts`/`index.tsx` public API, such as `@/entities/character`; importing a
private `ui`, `model`, `api`, or other path below another slice is forbidden.
Slices in the same layer cannot import one another. A slice may use relative
paths only for its own internals.

Root entry modules may only bootstrap `app`. The non-sliced `app` and `shared`
layers retain the relative imports needed for their own composition and shared
internals. Those exceptions do not permit an upward import or bypassing a
sliced-layer public API. The architecture check scans every TypeScript/TSX
module under `frontend/src`, including tests and source-side mocks, and treats static
and type-only imports, import types, literal dynamic imports, re-exports,
`require`/import-equals, literal Vitest/Jest module APIs (`mock`, `doMock`,
unmocking, and actual/mock loaders), aliases, and relative paths as dependency
edges. There is no legacy allowlist: any violation fails `pnpm lint:fsd` and
blocks merge.

Server state uses TanStack Query, client state uses Zustand, and HTTP/SSE calls
go through `frontend/src/shared/api/client.ts`.

## Verification

Run the narrowest useful check while iterating, then all affected gates before
review.

Push and pull-request CI select jobs from the complete change set:

| Changed area | Selected checks beyond the always-on policy checks |
|---|---|
| Root Markdown, documentation prose/images, issue/PR templates | None |
| Backend services, shared Rust crates, integration tests | Backend, integration, production smoke |
| Frontend | Frontend build/browser, desktop contract, production smoke |
| Tauri shell | Desktop contract and backend (includes Tauri dependency audit) |
| PostgreSQL schema/migrations | Backend, integration, desktop contract, production smoke |
| Launchers | Unix and Windows launcher contracts |
| Lean proof directory or `.agents/skills/novelworld-invariants/SKILL.md` | Lean proofs in the policy job |
| Shared build/configuration, workflows, or unknown paths | Full suite |

`tools/ci_scope.py` owns the conservative routing rules. Mixed changes take the
union; unavailable Git history falls back to the full suite. Scope self-tests,
specification checksums, and secret scanning always run. The required
`Rust Build & Test` check aggregates policy and selected-job results, so a failed
scope detector or failed selected check blocks merging even when unrelated jobs
are skipped. Manual verification (`make verify`) and reusable release CI run
the full suite. Docker image publication and portable builds retain their
existing release/manual triggers.

CI gives each triggered branch push its own concurrency group because the push
selects checks from its before and after commits. A newer run for the same pull
request still replaces the older run. Manual and release-tag runs are grouped by
their event and ref.

When CI selects Lean, the policy job runs `bash tools/lean/check.sh` after verifying
the pinned Linux toolchain archive. Proof failures block the required aggregate
check. The Lean result covers the proof models. Review that the models still
match the implementation.

### Backend

```bash
cargo fmt --all -- --check
cargo run --locked -p architecture-check -- self-test
cargo run --locked -p architecture-check -- check
cargo check --workspace --exclude integration-tests
cargo test --workspace --exclude integration-tests
cargo clippy --workspace --exclude integration-tests --all-targets --locked -- -D warnings
```

The architecture self-test checks SQL from both branches of a conditional,
SQL inside a macro, and an environment key inside `format!`. The configuration
fixture expects `LAYER008` for a standalone function in `main.rs`.
Rust snippet fixtures enable fact collection and state expected diagnostic
counts at their assertions.

Run `cargo test --locked -p novel-service --lib infrastructure::document::tests`
after changing EPUB extraction or its renderer. The document tests cover
English and Chinese chapter text in spine order, repeated spine resources,
malformed EPUBs, and archive and expanded-text limits.

Run `cargo test --locked -p novel-service --test canon_grounding_auth` to
check authorization status and cache headers on Novel routes. Compare
Content-Type and exact response bytes when changing an HTTP error.

Run `cargo test --locked -p llm-client retry_delay_cannot_outlive_the_total_deadline`
to check chat and embedding backoff over loopback HTTP. The paused Tokio clock
advances after each route accepts a retry. A separate zero-delay retry confirms
that loopback I/O can progress while the clock is paused. These tests check the
250 ms test deadline and dispatch count. Production latency requires separate
evidence.

Run `cargo test --locked -p narrative-service --lib principal_contract_tests`
for the Narrative HTTP contract tests. Compare status, cache headers, and
response bytes when changing an identity response.

Run `cargo test --locked -p novel-service --lib legacy_relationship_progress_matrix`
to check the legacy relationship handler. The 105 cases cover two readers, every
non-ready status, a pending book with no chapters, and graph read errors.
The ready books have one to three chapters.
The in-memory adapters check the returned graph or error and the exact operation order.
Database isolation and HTTP caching require separate evidence.

Run `cargo test --locked -p novel-service --lib novel_lease_` to check lease renewal.
The tests use Tokio's paused clock and scripted repositories for imports and
D20 rule generation. They check cadence, claim arguments, lease loss, and stopping.

Run the Canon extractor unit tests with `cargo test --locked -p novel-service --lib canon_story_extractor`.
The source fixture helper takes the chapter number, chunk index, final flag,
and source text explicitly.

Run the Canon chunk retry tests with `cargo test --locked -p novel-service canon_chunk`.
The tests use scripted responses to check correction feedback, the dispatch limit,
and source evidence in the saved checkpoint and Canon model. They run offline.

The Canon stop tests also check unread replies, remaining budget, and unpublished state.
Run `cargo test --locked -p novel-service --lib character_summary_` to check summary fallback.
The summary tests check exact prompts, the last truncation, and remaining budget.

Run the relationship validation matrix with
`cargo test --locked -p novel-service relationship_validation_covers_complete_and_chunk_responses`.
It checks endpoint resolution, descriptions, chapter citations, and a cross-chunk merge.
It uses synthetic responses and checks structural validation.

The `repository_contracts` suite uses PostgreSQL and a scripted model to check
Canon checkpoint recovery through the import retry handler. It checks which
requests are sent for valid and invalid current chunk and event grouping
checkpoints. A repaired chunk survives a grouping failure and is reused on
retry. The fixture waits for admission release before retrying. Successful
completion persists source evidence and removes the checkpoints. These finite
histories use synthetic source and model responses.

Keep chapter, events, choice text, IDs, and timestamps explicit when seeding
Narrative choice records for these tests.

Run the branch retry property with
`cargo test --locked -p narrative-service --lib branch_generation_retry_boundaries`.
It checks bounded response histories and reader authority before each retry.
It uses local fixtures. PostgreSQL linearization and provider quality require separate evidence.

Run `cargo test --locked -p narrative-service --lib world_turn_stops_at_first_rejection`
and `cargo test --locked -p narrative-service --lib client_world_revision_is_the_claim`.
The matrix checks which rejection wins when faults affect different stages.
It checks exact claim failures and the journal, provider, commit, and memory boundaries.
It uses in-memory repositories and a scripted provider. Database ordering
and provider behavior require separate evidence.

Run `cargo test --locked -p llm-client cumulative_stream_usage_is_invariant`
to check the SSE decoder and provider parsers at every byte split. This
synthetic test checks cumulative token accounting and failure handling offline.

Run `cargo test --locked -p llm-client embedding_honors_retry_after_and_records_exact_attempts`
and `cargo test --locked -p llm-client provider_metrics_count_logical_requests_attempts_usage_and_stream_terminals`
to check metric counts for selected labels using loopback fixtures.

Run `cargo test --locked -p narrative-service open_world_view_recovers_a_context_valid_active_turn_only`
to check recovery visibility before and after source admission. The fixture varies the claimed
turn number, source chapter, and action. The test checks the exact recovery fields and omission
of incompatible claims. It uses in-memory repositories and does not check PostgreSQL snapshot
consistency.

The backend architecture gate is static source evidence. It does not prove
database grants, complete timeout/drain behavior, recovery drills, alerting,
capacity, multi-replica safety, horizontal scaling, or public deployment.
Those claims require their own runtime or migration evidence.

Run the Agent memory manager tests to check reader prompt selection and memory projection.

```bash
cargo test --locked -p agent-service --lib domain::services::memory_manager::tests::
```

Run the Agent chat lease tests for the heartbeat schedule and the blocked commit
fence. The paused Tokio clock uses the production 30-second heartbeat interval.
The stream test combines zero through three granted renewals with a denial, a
repository error, or a successful commit. It checks the provisional delta,
exact renewal identity, terminal event and saved messages, then watches for
late writes and renewals. The receiver-drop test separately checks that a
healthy commit can finish without its receiver.

```bash
cargo test --locked -p agent-service --lib nonstreaming_completion_keeps_its_lease_alive
cargo test --locked -p agent-service --lib lease_loss_aborts_a_blocked_commit
cargo test --locked -p agent-service --lib stream_waits_for_commit_and_survives_receiver_drop
```

[TimingLease.lean](tools/lean/TimingLease.lean) models the corresponding
`pending_operation_interrupted` and `terminal_trace` decisions. The test gate
keeps completion pending when renewal fails. When both branches are ready,
the biased guard can select completion first. The paused clock and repository
double exercise these schedules without establishing real scheduling bounds,
PostgreSQL commit visibility, or transport cancellation.

Run the Agent chat revision histories with
`cargo test --locked -p agent-service --lib chat_world_revision_histories`.
Both chat paths cover stable and unavailable final context and each single-byte
revision change with either updated branch facts or no branch context. The histories
check the captured prompt, failed attempts, stream termination, and same-key retry.
They use a scripted model and a fixed sequence of context reads. Real
PostgreSQL race coverage lives in the integration suite. Provider quality
requires separate evidence.

Run `cargo test --locked -p agent-service --lib chat_entry_rejection_histories`
to exercise both chat entry paths against the same 12 rejection inputs.
The matrix checks typed errors, claim timing and identity, failure disposition,
and absence of model dispatch or message writes using scripted repositories.

For monitoring configuration or notification changes, run:

```bash
bash infra/monitoring/drill.sh --rules-only
python3 tests/e2e/notification_drill_test.py
python3 infra/monitoring/notification_drill.py
```

The notification check uses four owned disposable containers and pinned images.
It requires a local Linux Docker engine and Linux `iproute2`.
It checks that the application fixture cannot reach the Alertmanager API.
It tests retries, timeout handling, restart deduplication and resolved notifications.
It removes only its project resources and makes no real receiver or provider call.
It does not qualify operator receipt, paging or journey SLOs.

The import ordering tests exercise the production batch, Canon, and character
planners with bounded generated inputs. Use the existing commands in
[Canon planning](tools/lean/Canon.md) and [character scan parts](tools/lean/Parts.md).
Read those guides for the abstract batch and UTF-8 premises. The tests check
local row and byte order, including intended character-scan overlap. Database
packet sizes and provider outcomes require separate evidence.

Run the bounded protocol models with Python 3, Java and curl:

```bash
python3 tools/model-check/check.py
```

The checker verifies the pinned TLC jar before use. For offline use, pass the
path to a local copy of the same jar. Backend CI runs this command.
It checks one world with two request keys and two attempts per key, one import
with its three-claim limit, one summary window with up to three claims, and
[account erasure across restore](./docs/BACKUP_RESTORE.md#bounded-account-visibility-check)
with two accounts and up to two attempts. The check exhausts each bounded model
and requires named traces for reachable scenarios and deliberate changes that
break an invariant.

For Lean proofs over arbitrary finite traces, see the
[durable protocol proof guide](./tools/lean/README.md) and run
`bash tools/lean/check.sh`.

The world model assumes a consistent choice projection and explicit source
coordinates. It allows one authorized, adjacent advance for the same reader
and novel. Admission abstracts the checks that authorize the next chapter.
Both writers take the same world-state row lock before deciding. The model
treats those authority decisions as atomic and omits network liveness.
Rust and PostgreSQL behavior require the integration tests below.

No row holds authority at initialization. A grant checks the current source
and can supersede an expired row. Expiry and renewal keep the source.
Completion checks it and moves the row to projection-pending. Failure and
terminal projections release authority. Admission advances the source only
when no live, expired, or projection-pending row exists. Exact replay returns
the original journal result even after admission. The model also reaches a
first grant at the new source.

Every request shape is available for an absent key. For an existing key, all
unequal requests give the same conflict and preserve durable state. The model
takes one representative of that outcome. A reply is cleared before the next
transaction because no transaction reads it. Clearing preserves durable state,
and all reply values remain observable for the invariants and witnesses.

The world model includes a change in protagonist visibility between two
projection attempts. A lost acknowledgement and a reader rewind can leave one
stored fact on a turn whose projection ends as `skipped`.
Run `cargo test --locked -p integration-tests --test repository_contracts` against
the disposable PostgreSQL database below to check the implementation.

In `repository_contracts`, use `insert_test_user` for standard user setup.
Use `delete_fixture_user` for terminal teardown
of one fixture user. Keep deletions that exercise product behavior and any
deletion followed by another operation explicit.

Use `fixture_write!` for standalone successful fixture INSERT, UPDATE, and
DELETE statements on a named pool. Pass the pool, SQL literal, and bind
values in order. Keep reads, transaction writes, and statements whose results
or errors are checked as explicit SQLx calls.
Use the same macro for standalone literal DDL without binds in the auth and
legacy migration fixtures on disposable PostgreSQL.

Use `raw_world_state` to inspect persisted JSON, including malformed fixtures.
`world_state_row` uses `get_or_create` and returns a domain object.

Run `cargo test --locked -p integration-tests --test repository_contracts
production_repositories_match_fresh_schema -- --exact` against freshly migrated
PostgreSQL. The chat cases check stale claims, rewind visibility, lease reclaim,
and rollback on a duplicate message ID.

Run retained-source replay checks with a loopback S3 fixture and the disposable
PostgreSQL database below.

```bash
cargo test --locked -p novel-service --lib adapter_preserves_source_objects_and_replay_boundaries
cargo test --locked -p integration-tests --test repository_contracts source_stage_retry_stores_distinct_recovery_guidance
```

Run `cargo test --locked -p integration-tests --test legacy_migration -- --test-threads=1`
against disposable PostgreSQL with `psql` installed. Shared setup uses fixed
fixture database names, explicit schemas, and the original pool limits. The
stored turn, choice, and template cases test INSERT and UPDATE against fresh
and upgraded schemas, with one sample per JSON kind (null, boolean, number,
string, array, object).
SQL NULL and absent choice keys are separate cases from JSON null. This finite
domain establishes the tested stored shapes. Arbitrary JSON semantics and
concurrent migration safety need separate evidence.

The legacy chat drift cases keep damage SQL, expected error, and repair SQL
together. Progress rollback compares both relations before and after the
failed migration.

The chat replay ranges assume append-only numbering in `ALL_MIGRATIONS`.
Check both ordered sequences if the full list changes.
[#1199](https://github.com/Wisdoverse/novelworld/issues/1199)

Run `cargo test --locked -p novel-service --lib lore_search_keeps_the_first_32_distinct_candidates`
to compare lore terms with the ordered candidate stream. The generated inputs
include a 1,000-character query. The [lore term model](tools/lean/LoreWriter.md#query-term-limit)
covers the 32-term bound and the old overflow.

The lore backfill test exercises all eight survivor sets of three stored
windows on that disposable PostgreSQL instance. It checks row identity,
content, and tuple markers per chapter before and after replay. See
[the lore backfill model](tools/lean/Catalog.md#lore-backfill) for the
logical guard. The tuple checks cover this schedule and do not establish
lock behavior under arbitrary interleavings.

To run the Diagnostic budget properties, start and migrate the disposable
PostgreSQL database shown in the integration test instructions below. Run the three test groups.

```bash
cargo test --locked -p integration-tests --test diagnostic_budget
cargo test --locked -p integration-tests --test legacy_migration zero_cost_diagnostic
cargo test --locked -p llm-client diagnostic_transport_tests
```

The owner test counts one attempt per receipt. It adds the full quote for
each open receipt and actual usage for each settled receipt. It checks these
totals after each operation in a bounded set of histories. The migration
test inserts every compiled quote into fresh and upgraded receipt tables.
The transport tests record requests at local HTTP endpoints. Chat and embedding
require a JSON object for the grant, its binding and its reservation amount.
The synchronous chat test checks grant, dispatch, and settlement order with
the default allowance and explicit allowances from one to five. It checks
that each settlement uses the grant for the completed request. Scripted HTTP
429 and 503 responses test the shared retry limit before and after JSON
fallback. These finite loopback histories provide evidence for client behavior.

Changes to diagnostic LLM dispatch, its owner ledger, or lifecycle fixture also
run the offline budget boundary gate on Linux with Docker and OpenSSL:

```bash
cargo build --locked -p user-service -p novel-service -p agent-service -p narrative-service
cargo build --locked -p llm-client --example diagnostic_budget_driver
python3 tests/e2e/diagnostic_budget_lifecycle_test.py
python3 tests/e2e/diagnostic_release_docker_spy_test.py
python3 tests/e2e/diagnostic_journey_test.py
python3 tools/llm-budget/test_verify.py
python3 - <<'PY'
import runpy
import subprocess
fixture = runpy.run_path("tests/e2e/diagnostic_budget_lifecycle.py")
for name in ("PYTHON_IMAGE", "PG_IMAGE", "REGISTRY_IMAGE"):
    subprocess.run(["docker", "pull", fixture[name]], check=True, timeout=180)
PY
python3 tests/e2e/diagnostic_budget_lifecycle.py \
  --owner-binary target/debug/user-service \
  --client-binary target/debug/examples/diagnostic_budget_driver
```

Set the mode explicitly when a unit test needs a directory to be public.
The cold-report test checks the rejection code before inventory or evidence
writes.

Images are fetched before isolation. The fixture packages the four normal
service binaries (from the same directory as `--owner-binary`) without source
or credentials, uses a temporary loopback-only registry for real repository
digests, and invokes the existing release capability preflight unchanged.
The budget/provider test uses synthetic credentials, real PostgreSQL and
production client constructors on a unique Docker internal network; it never
loads an operator key or forwards to a provider. It removes only its own
containers, anonymous volumes, image references and network, including on
ordinary cancellation (not SIGKILL); shared base images/build cache remain.
On hosts with exhausted Docker address pools,
`--subnet` accepts an unused RFC1918 `/28` after Docker/host-route overlap checks.
The same fixture executes real `release.sh`, Compose config/pull and digest
probes against an explicitly synthetic Git/release-state fixture. Invalid
candidate, current and previous artifacts must fail before any deployment
command is attempted, preserving the ledger, running owner/PostgreSQL and
provisioning marker. A command spy forwards permitted operations to real Docker
and refuses unexpected deployment commands; it never substitutes fake success.
Failed preflight leaves Git at the target metadata commit. A subsequent valid
`preflight` succeeds without restoring that checkout; this is safe reentry,
not automatic checkout recovery.
This proves release/capability refusal, dispatch/accounting and owner recreation
boundaries, not release-built artifacts, a supported base-to-candidate release
upgrade or live-model qualification.

Native Rust release images require source-to-binary freshness inside the
existing locked BuildKit cache. Before release compilation, clean only workspace
release artifacts with `cargo clean --locked --release --workspace`; retain
third-party compiled dependencies and registry/layer caches, and never prune a
shared host Cargo target. Historical git-archive source mtimes can otherwise
make Cargo reuse workspace binaries from another source revision, so a completed
Docker `RUN` is not proof that changed source was compiled. Require build evidence
that Cargo compiled the changed source. For a registered release pair, a genuine
B runtime change must yield at least one affected application image with both a
different image ID and at least one different filesystem layer. Docs/cache-only
changes and unchanged runtime inputs need not change every image or binary.
The historical C→B Diagnostic path used merged A (#428),
cache-freshness C (#432), and remote-profile B (#429); eligibility required an
actual merged C baseline and strict-descendant B candidate with the guard on
both sides.
For a prospective V7 source pair and its artifact, prestart, scan, budget, and
authorization gates, follow the [Qualification Policy](docs/QUALIFICATION_POLICY.md)
and the current execution record in [issue #378](https://github.com/Wisdoverse/novelworld/issues/378). Independent review applies only
to the recorded source pair and inputs. A change requires a new review. Source
eligibility does not transfer historical evidence, renew a frozen or consumed
registration, or claim live or formal qualification.

For V7 web frontend inputs, use the Qualification Policy's input classification
and byte-change rules. Unchanged frontend bytes require independent review of
identical active web inputs, complete compiled and served maps, and HTTP
equality. The policy permits exact desktop-path or test-package exclusions only
with complete consumer proof. Record every package, manifest, and lock change.
Unknown use blocks exclusion. Directory and whole-lockfile exemptions are
forbidden. A development-dependency label is not proof. Keep required dependency and
desktop CI, scans, SBOMs, and risk review. Active web-input changes require
different full compiled and served maps and the corresponding frontend layer.
A Rust change cannot bypass this requirement. Apply exclusions only in fresh
exact-pair reviews under the merged policy revision. Historical artifacts and
Frozen records retain their original rules, identities, and results.

For Vision journey tooling changes, also run
`python3 tests/e2e/live_deepseek_journey.py --self-test`. CI runs
`diagnostic_journey_test.py` with the digest-pinned `test-postgres` service and
destroys its volume afterward. The PostgreSQL selector test mutates public rows
and therefore requires `NW_H4_TEST_POSTGRES_DISPOSABLE=1`; never point it at a
shared database. The suite checks single-start registration, committed source
identity, synthetic receipt reconciliation, cancellation, bounded terminal
handling, public-report privacy, and latest-Canon player-entry selection without
a provider call. These checks do not replace the mandatory real release-image
cold-adoption/Settings and lifecycle wiring evidence tracked in #322. No
protected operator key is needed or authorized by these gates.

The same lifecycle fixture has a separate `--journey-images` mode for actual
cold-adoption wiring. Its JSON map contains the four paying services plus
`gateway` and `frontend`, all built with the repository's release Dockerfiles.
This Linux-only mode requires `socat` and an explicitly selected unused RFC1918
`/28` subnet for static loopback ingress. Docker requires an explicitly configured
network subnet for a static container IP; an automatically allocated default
pool is insufficient. The fixture rejects overlap with Docker networks or host
routes. The subnet below is an example; select a free subnet on your host.
Use a pre-created mode-0700 output directory outside the checkout:

```bash
python3 tests/e2e/diagnostic_budget_lifecycle.py \
  --journey-images /private/path/six-release-images.json \
  --journey-output /private/path/empty-cold-adopt-evidence \
  --subnet 10.254.241.0/28
```

This mode reuses the internal-network TLS fixture and supported `release.sh`
cold adoption. Only a private synthetic checkout changes Compose network/CA/
proxy wiring. It assigns nginx a checked unused internal IPv4 address and removes
its Docker published port; a host `socat` listener starts on the random loopback
port before adoption, forwarding only to that nginx address on port 80. The
fixture verifies the actual nginx address after adoption and stops the exact
forwarder's process group on success or failure. This avoids relying on Docker
internal-network port publishing without giving product containers public egress.
Runtime images and release implementation are not replaced.
Private output retains forwarding-process recovery metadata and the pre-adoption
Docker inventory. A failed stop gets one bounded cleanup retry; unproven removal
still fails the fixture. Production Compose Smoke runs this gate after the
existing release-image dispatch/refusal matrix, without publishing private output.

The optional `--cold-report-dir` accepts a separate empty mode-0700 directory
outside the checkout and private evidence tree. It retains only fixed stage,
shutdown and service-state summaries, including bounded PostgreSQL startup hints.
There are at most six exclusive JSON files, each limited to 16 KiB.
CI uploads these safe summaries only when the cold-adoption step fails.

Cold-adoption stdout reports only the zero/nonzero case and fixed boolean stage
presence/terminal flags after the journey's terminal handling, including failure;
private reports and identifiers
remain local. These flags do not replace the fixture's blocking assertions.
The summary also maps the first preserved failure code to fixed allowlist
booleans, marks an unclassified string code, and reports whether base release
timings were recorded. The output contains no raw failure codes or timing values.
Terminal failure flags record exact codes anywhere in the terminal failure list,
including metric reconciliation, metric collection, invalid LLM metrics, an
unsealed terminal budget, and terminal evidence failure. A false flag means
the list did not contain that code. Stage success requires separate evidence.
A second fixed boolean summary recognizes release phase markers and selected
failure classes from at most 1 MiB of the private adoption log. Missing or larger
logs do not produce phase evidence; raw lines and unknown values are never emitted.
Failed adoption also observes the seven fixed application containers before
terminal cleanup: exact name/project ownership precedes ID-addressed log reads.
One 15-second deadline bounds all reads (at most two seconds and 64 KiB per call,
80 log lines per container). Only fixed state fields, health enums and startup
error-word booleans reach stdout; missing containers and unproven observations
are distinct. Error-word matches are hints, not root-cause proof. Observation
failure cannot replace the adoption failure or skip terminal cleanup; cancellation
does not start this observation. No raw container logs are published or retained.
Outer fallback cleanup shares a 60-second deadline, with Docker calls capped at
10 seconds each. CI sends a soft TERM after 15 minutes, reserving 10 minutes for
terminal handling before a hard kill; SIGKILL/host loss still has no cleanup
guarantee and never makes a failed registration resumable.
Exact owned-container removal also removes its anonymous volumes (including
the PostgreSQL image's parent mount). Named PostgreSQL volumes remain governed
by the independent durable-evidence check; no volume pruning is used.
Separate zero/nonzero registrations exercise Settings, the runner's generated
environment, consistent owner/PG checkpoints and restart persistence. Since
these are partial fixtures, the full journey's missing-quality-sample gate
must fail; terminal handling preserves the owned PG volume. After checking
the durable receipts and exact retained-volume ownership, the fixture performs
non-paid cleanup of that volume. Private evidence remains in the output
directory. A single-image cold adoption is not a genuine version upgrade or
a live-model/whole-journey PASS. Run the existing `--runtime-images` matrix
separately as well; cold adoption does not replace its dispatch/ACK-loss cases.

Production Compose Smoke also invokes the same fixture with
`--runtime-images <json-file> --client-binary <path>`: a map from each of the
four service names to its existing local image built by `Dockerfile.rust-service`.
This repeats the full dispatch, owner-recreation and release-refusal matrix
without building replacement service images. Published test-local digests must
retain the original image IDs, and cleanup preserves the source references.
Each random fixture repository assumes one writer because Docker has no atomic
compare-and-remove operation. Cleanup verifies recorded image IDs, removes
owned tags first, and checks residual digests for other tags in the same
repository. One full image inventory verifies the final state, including
possible residual digests after an ambiguous push. The in-memory lifecycle test
verifies that cleanup removes a recorded digest after its tag disappears and
preserves unrelated references to the same image ID. Unexpected identities or
unrecorded digests are preserved and fail cleanup if they remain. A source
image ID must already have a tag or digest so cleanup can preserve the image.
Each call still has a ten-second cap within the shared sixty-second cleanup deadline.
For a narrower capability-only diagnostic, `--capability-images <json-file>`
does not provision a database or start the product. Neither mode proves a
successful different-version upgrade/rollback journey; that remains #230.

### Import recovery guidance

Run both suites after changes to persisted import failure guidance or shelf actions.

```bash
cargo test --locked -p novel-service --lib import_failure_guidance_tests
cargo test --locked -p novel-service --lib public_serialization
cd frontend
pnpm test ShelfPage.test.tsx
```

Novel checks reader responses for typed failures across attempt counts. The shelf
checks the corresponding guidance and click behavior in both supported languages.
The tests use scripted failures. They provide no evidence for successful re-import,
recovery time, or live model quality.

### Frontend

```bash
cd frontend
pnpm install --frozen-lockfile
pnpm audit:dependencies
pnpm type-check
pnpm lint
pnpm lint:fsd
pnpm test
pnpm build
```

`pnpm lint:fsd` proves only the statically detectable import boundary contract.
It does not prove that a feature has the correct semantic owner, that runtime
loading succeeds, or that user-visible behavior is correct; type, unit, build,
and applicable browser gates remain required.

After a change to `frontend/Dockerfile` runtime packages, identify the
Alpine branch of the pinned runtime image. Check every direct package pin
against that branch's `x86_64` and `aarch64` indexes. Run the full package
installation from the pinned image. Verify the installed versions and the
libc dependency. Run `nginx -t` in the resulting frontend image. Run the
existing [Production Compose Smoke](.github/workflows/ci.yml) gate.

Run `pnpm test PlayerEntryForm` to check the original-player form with
`requestSubmit()`. The component tests inspect the exact callback payload and
verify that blocked forms make no callback. The template and submit mutations
are mocked. Browser checks cover the player entry flow against scripted routes.

Run `pnpm test ChatPanel` to check history across chapter, novel, and reader
identity changes. Use a fresh panel element for each render and rerender.
Set the separate history permission only in cases that exercise it.

The App route tests cover the signed-out home start action, `/register`, and
`/login` in English and Simplified Chinese. Preload the real pages during
suite setup. Wait for the setup query, its scheduled notification, and the
real page imports in `act` before you check the accessible headings. Click
the home start button to exercise navigation. These checks cover route
selection and initial mode in jsdom.

Run `pnpm exec playwright test` for user-flow, responsive, or accessibility
changes. Wait for mounted toast and chat entry states before accessibility or
geometry checks. In one chat poll sample, require CSS visibility, positive
width and height, opacity one, and an absent or identity transform. The poll
establishes readiness only at the accepted observation. Check transient notices
through scan completion.

Run the PostgreSQL/Redis integration suite when changing persistence,
migrations, caching, or cross-service data contracts:

```bash
docker compose -f docker-compose.test.yml up -d --wait test-postgres test-redis
docker compose -f docker-compose.test.yml run --rm test-migrate
cargo test -p integration-tests
TEST_DATABASE_URL=postgres://test:test@localhost:25432/novelworld_test \
  cargo test --locked -p novel-service --test community_series_http -- --ignored
TEST_DATABASE_URL=postgres://test:test@localhost:25432/novelworld_test \
  cargo test --locked -p novel-service --test world_source_http -- --ignored
TEST_DATABASE_URL=postgres://test:test@localhost:25432/novelworld_test \
  cargo test --locked -p novel-service --test import_metrics -- --ignored
docker compose -f docker-compose.test.yml down -v
```

Run both ignored `world_source_http` tests against freshly migrated PostgreSQL
when changing source routes or next-source progress. Keep the public GET
principals explicit and the missing-token internal GET separate. The tests
cover saved reads through a separate read-only router and join concurrent
advances before checking progress.

Use [the shared PostgreSQL test setup](tests/integration/tests/common/mod.rs)
for direct connections to the integration test database. Set the connection cap
explicitly for each fresh pool. Use local setup for specialized connections.

Run `cargo test --locked -p integration-tests --test repository_contracts
community_series_consensus_preserves_consent_privacy_and_erasure -- --exact`
against freshly migrated PostgreSQL. The fixture checks fresh suggestions
after consent and membership changes, plus export and account erasure.

For committed chat history, run `cargo test --locked -p integration-tests --test
repository_contracts chat_history_is_scoped_by_the_committed_reader_identity`
against freshly migrated PostgreSQL. The fixture checks the exact prompt and
paged history sequences against committed message pairs, including a rewind,
reader identity, equal timestamps, and chapter-chat visibility for legacy
and guarded clients. This verifies repository behavior.

Run `cargo test --locked -p integration-tests --test repository_contracts
narrative_node_first_writer_is_immutable_under_concurrent_and_repeated_save -- --exact`
against freshly migrated PostgreSQL to check the single-choice node fixture.
The same suite covers choice ordering, entry races, and the chat revision fence.

The production-shaped development base uses PostgreSQL-backed cache mode and
does not start Redis. To exercise the optional production Redis projection,
set `CACHE_MODE=redis`, a strong URL-safe `REDIS_PASSWORD`, and the matching
`REDIS_URL`, then add `--profile redis`; the root launchers derive these
together and are the supported path. The independent integration Compose file
above always starts its isolated unauthenticated test Redis.

### Disposable PostgreSQL recovery drill

The backup/restore drill uses a local E2E stub for model, embedding, and image
requests. It needs no external provider credentials. The drill runs destructive
`down -v` steps, so use a disposable checkout with no private `.env`, synthetic
secrets, and a Compose project that owns no retained data. Select unused
loopback ports before starting.

```bash
set -euo pipefail
suffix="$(date -u +%Y%m%d%H%M%S)-$$"
export COMPOSE_FILE=docker-compose.yml:docker-compose.e2e.yml
export COMPOSE_PROJECT_NAME="nw-recovery-$suffix"
export CONTAINER_PREFIX="nw-recovery-$suffix"
export NGINX_HTTP_BIND=127.0.0.1 NGINX_HTTP_PORT=28080
export E2E_GATEWAY_PORT=28081 E2E_LLM_STUB_PORT=28082
export E2E_API_URL="http://127.0.0.1:${NGINX_HTTP_PORT}/api"
export E2E_LLM_STUB_URL="http://127.0.0.1:${E2E_LLM_STUB_PORT}"
export POSTGRES_IMAGE='pgvector/pgvector:pg18@sha256:2ba9ca5f2e7daa0f0e7723cba1ee9167bab54efd3640516a44ac1a928dd67e7a'
export POSTGRES_PASSWORD="$(openssl rand -hex 32)"
export JWT_SECRET="$(openssl rand -hex 32)"
export RUNTIME_CONFIG_KEY="$(openssl rand -hex 32)"
export INTERNAL_SERVICE_TOKEN="$(openssl rand -hex 32)"
export LLM_API_KEY="$(openssl rand -hex 16)"
# Optional cross-image restore: use an immutable digest already cached locally.
# export E2E_RESTORE_POSTGRES_IMAGE='registry/image@sha256:<digest>'
docker image inspect "$POSTGRES_IMAGE" >/dev/null
[ -z "${E2E_RESTORE_POSTGRES_IMAGE:-}" ] || docker image inspect "$E2E_RESTORE_POSTGRES_IMAGE" >/dev/null
docker compose up -d --wait
tests/e2e/backup_restore_drill.sh
docker compose down -v
```

Run the backup/restore drill only in this owned disposable project. Stop and
preserve the stack if any command fails. The command
does not prove image compatibility, deployment adoption, or the RTO target;
those claims require the corresponding completed native evidence.

The required Compose core journey admits source chapter 2 into an existing
source-1 world without provider work, commits a subsequent event outcome,
checks exact source replay after service restart, and stops Agent during a world turn and checks
durable pending state, the no-overtake barrier, scanner recovery before replay,
and exact replay without another model call. Changes to its script trigger
these drills on PRs. This fixture-based check does not prove live model quality
or release-upgrade recovery. Run it only in the existing isolated CI topology,
not against a personal deployment; the script uses fixed test container names.

The authoritative required gate is [CI](./.github/workflows/ci.yml). To dispatch
that exact workflow for a clean, pushed commit and wait for the result, run:

```bash
make verify
```

This command requires authenticated GitHub CLI access and intentionally creates
one workflow run. It fails closed for dirty, detached, untracked, or unpushed
checkouts.

## Review standard

A pull request is ready for review when it explains:

- the user or operational problem and what is deliberately out of scope;
- externally visible behavior and compatibility impact;
- security, privacy, data, reliability, accessibility, and cost risks;
- automated and manual evidence, including important negative cases;
- rollout, abort signals, rollback or forward recovery;
- monitoring or logs used to detect failure;
- documentation changed, or why no document is affected.

Use `N/A` with a reason instead of omitting a category. Screenshots are required
for visible UI changes. Database migrations must be forward compatible with the
release and rollback procedure in [DEPLOY.md](./DEPLOY.md).

Reviewers block changes that violate architecture boundaries, weaken a contract
without an approved replacement, claim unsupported behavior, or lack evidence
proportional to risk. `Done` means the final commit is merged to `main` and the
required CI is green.

## Documentation

Use the [documentation index](./docs/README.md) to find the owner. Update the
existing contract or procedure that owns a behavior instead of copying it into a
new guide. State each material document’s audience, owned decision, profile,
evidence, and failure boundary; update behavioral documentation in the same PR.
Keep normative targets, current support, and evidence distinct; link to code,
tests, migrations, and versioned records rather than repeating them. Use
repository-relative links and concrete commands. Do not promote a target or
roadmap item to current support without its required evidence.

Use an [ADR](./docs/adr/0000-template.md) only for durable service-boundary,
ownership, trust, public-contract, consistency, availability, or dependency
decisions. Land an accepted ADR with its implementation; routine choices stay
in the PR.

### English technical writing

Use [ASD-STE100 Issue 9](https://www.asd-ste100.org/about_STE.html) as a writing
reference. Read its [FAQ](https://www.asd-ste100.org/STE_faq.html). Use the
[downloads page](https://www.asd-ste100.org/STE_downloads.html) to request the full
standard and dictionary.

Apply these project rules to English technical documents, comments, default interface
instructions, and GitHub records. Preserve Chinese documentation, translations,
literary and parser examples, and story-generation language.

- Use at most 20 words per instruction sentence and 25 words per descriptive sentence.
- Use short sentences and active voice. Give each sentence one purpose.
- Write procedures as commands. State required conditions before actions. Give
  each step one action.
- Use fixed technical terms. Define each term when you first use it. Use an
  approved word only with its approved meaning and part of speech.
- Use American English. Include the articles and words that complete each sentence.
- State what failed and what the reader should do next in each error message.
- Keep API names, protocol values, and commands exact. Do not paraphrase them.
- State what evidence proves and what it does not prove. Do not call skipped
  evidence a pass.

Before you claim full ASD-STE100 compliance, do a review against the full standard
and dictionary. Review existing text before you claim that it obeys ASD-STE100.
Keep all repository safety, architecture, approval, budget, test, and release rules.

## Commit messages

Use [Conventional Commits](https://www.conventionalcommits.org/):

```text
feat: add source-bounded lore retrieval
fix: commit chat turns before emitting done
docs: clarify restore evidence
refactor: consolidate provider retry policy
test: cover import lease recovery
chore: update approved dependencies
```

## License

By contributing, you agree that your contributions are licensed under the
[MIT License](./LICENSE).
