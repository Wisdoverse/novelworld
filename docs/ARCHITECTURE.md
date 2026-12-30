# NovelWorld Architecture

This is the current high-level boundary map. [`AGENTS.md`](../AGENTS.md) is the
task router and hard-constraint entrypoint; this document and
[`CONTRIBUTING.md`](../CONTRIBUTING.md) own the detailed architecture and
engineering rules. Runtime code, migrations, and tests own current behavior.
Product support and evidence limits are in the
[`product contract`](./PRODUCT_CONTRACT.md).

```text
Browser (React static app)
  -> Nginx (:80, private-preview HTTP)
  -> Gateway (:8080, JWT validation and SSE passthrough)
     -> User Service (:8001)
     -> Novel Service (:8002)
     -> Agent Service (:8003)
     -> Narrative Service (:8004)
  -> PostgreSQL 18 + pgvector
  -> optional Redis message projection
  -> optional private S3-compatible source storage
  -> operator-configured model and image providers
```

The default Compose stack is a private single-node preview. It does not provide
the TLS, CORS, abuse, policy, recovery, or operational qualification required
for public Internet hosting.

## Quality attributes

The architecture is optimized for correctness and recoverability inside the
private single-node profile:

- **Consistency:** PostgreSQL commits are the success boundary for user-visible
  turns; caches and generated assets cannot make an uncommitted turn complete.
- **Replay safety:** accepted asynchronous work and model-backed turns use
  durable jobs or idempotency keys so retries do not duplicate committed work.
- **Privacy:** identity is derived at the gateway, data ownership remains
  service-local, and deletion/export behavior is explicit in lifecycle
  contracts.
- **Availability:** liveness is process-local, readiness includes required
  dependencies, and overload fails with bounded retryable responses instead of
  accepting unbounded work.
- **Operability:** structured logs, health/readiness probes, Prometheus metrics,
  release manifests, and recovery drills are the supported diagnostic surface.

The measured objectives and topology decision are specified in the
[`single-node-v1 capacity contract`](./OPERATIONS.md#single-node-v1-slo-and-capacity-contract).
These attributes do not imply multi-region availability, zero data loss, or
public-service qualification.

## Deployment profile decisions

Version: **`deployment-profile-v1`**. The supported deployment profile is the
private self-hosted preview defined in [`PRODUCT_CONTRACT.md`](./PRODUCT_CONTRACT.md)
(deployment envelope and responsibility boundary); PRODUCT_CONTRACT remains the
authority for what is supported now. This document records the H2 boundary
decisions for that profile and approves nothing beyond it.

### Profile statement

- **Supported:** operator-run, single-node, private self-hosted deployment
  with users operator-admitted via network isolation (no application invite
  gate) and operator-terminated TLS.
- **Not supported:** internet-hosted/public operation. The public edge is
  treated as defensive analysis only ([`THREAT_MODEL.md`](./THREAT_MODEL.md)),
  and the ROADMAP gates any internet-hosted claim.

### Boundary decisions

0. **L0 bootstrap — launcher duty.** Before any Compose process starts, a fresh
   interactive launcher guides the bundled PostgreSQL role and database names,
   generates the database password, commits the local completion marker last,
   and restarts itself once. Existing valid or automation-preseeded values
   migrate without a prompt; unconfigured non-interactive execution fails
   closed. This is not a browser endpoint and does not expose Docker control.
1. **TLS — operator duty.** The deployment terminates TLS at an
   operator-provided edge in front of the compose stack (PRODUCT_CONTRACT
   responsibility boundary). The shipped nginx profile serves plain HTTP
   with baseline security headers; it is not a TLS substitute.
2. **Registration verification / invites — not applicable, deliberately not
   built.** Users exist because the operator creates them (first-run admin
   setup) or because an operator-admitted person registers against the
   operator's own deployment; admission is the private network boundary,
   not an application gate. No email verification, invite tokens, or
   public signup (the schema carries an always-false `email_verified`
   field that no flow ever sets). Reopens only for a public profile.
3. **Content-safety boundary — not built, not applicable.** There is no
   public submission or generation surface; every user is operator-invited.
   Moderation, complaints/takedown, and reporting machinery do not exist and
   must not be assumed (PRODUCT_CONTRACT responsibility boundary). Reopens
   only for a public profile.
4. **Provider boundary — operator-configured.** Any OpenAI-compatible
   provider URL/model/key may be configured by the operator after the
   administrator-only first run. The protected settings flow offers preset
   providers; an environment override remains read-only. Per-principal quotas, global spend
   ceilings, and kill switches are deferred to a public profile and are not
   built for the private one.
5. **Privacy, consent, retention — operator duty with implemented
   boundaries.** What leaves the deployment (novel excerpts, prompts, chat
   content, provider calls) is disclosed in [`DATA_RETENTION.md`](./DATA_RETENTION.md)
   and [`SECURITY.md`](../SECURITY.md) (LLM Security); export and erasure obligations are
   implemented and drilled (ACCOUNT_EXPORT.md, DATA_RETENTION.md). Provider
   contract review and user consent are operator duties, not implemented
   features. Data minimization has no separate implemented control beyond
   the retention and erasure paths and must not be claimed.
6. **Software supply chain — implemented boundaries.** Backend and shipped
   frontend dependency vulnerability gates (cargo-audit and production-only
   pnpm audit), committed-secret scanning (gitleaks),
   license/source policy (cargo-deny), container image scanning (trivy), and
   digest-pinned release manifests with a rollback state machine
   (release.sh). See [`SECURITY.md`](../SECURITY.md) 'Dependency Policy' and 'Release Rollback'.
   CycloneDX SBOMs are generated per release (docker.yml) and locally via
   `infra/security/generate-sboms.sh`, digest-bound; deploy-time SBOM
   admission and platform-native signing remain open H2 work. The release-file
   provenance workflow and documentation are implemented under [Issue #274](https://github.com/Wisdoverse/novelworld/issues/274),
   which owns the exact source, run, and native acceptance evidence.
7. **Incident response — existing procedures.** The operator runbook is
   [`OPERATIONS.md`](./OPERATIONS.md) (health checks, playbook index, ownership).
   Secret rotation
   ([`SECURITY.md`](../SECURITY.md) and its e2e drill), the bad-release edge drill, the release/rollback
   state-machine drill, and the provider-outage drill (fail-closed import,
   bounded source-free errors, settings non-disclosure, recovery retry) are
   implemented and verified locally. Provider credential rotation against a
   live provider and the remaining incident scenarios stay open H2 work.

### Reopening criteria

Selecting a public or internet-hosted profile reopens: registration
verification/invites, per-principal and per-operation quotas, global spend
ceilings and kill switches, moderation/complaints/takedown, an enforceable
public content-safety boundary, and provider qualification per
[`QUALIFICATION_POLICY.md`](./QUALIFICATION_POLICY.md) — the ROADMAP H2 scope
owns those decisions.
## Ownership

- **Gateway** authenticates external requests, injects `X-User-Id` and
  `X-User-Role`, applies public routing/admission, and preserves SSE framing.
- **User Service** owns users, password hashes, JWT/refresh tokens, first-run
  configuration, and account-level privacy orchestration.
- **Novel Service** owns shared canonical novels, per-user shelf associations,
  chapters/chunks, characters, canon models, reading progress, source ingestion,
  and optional retained source objects.
- **Agent Service** owns chat turns/messages, memory records, and the bounded
  Redis message projection.
- **Narrative Service** owns narrative nodes, player entities/timelines, world
  state, choices, and the world-turn audit/replay ledger.

Services communicate over HTTP; inter-service clients live under
`infrastructure/http/`. Runtime business SQL is restricted to the relation
owner declared in `tools/architecture/table-ownership-v1.json`. A single
PostgreSQL instance is a deployment choice, not shared business ownership.
External databases, Redis, object storage, model providers, password hashing,
and HTTP services are reached through domain ports and infrastructure adapters.

For the opt-in D20 preview, [ADR 0001](./adr/0001-source-bound-advanced-game-rules.md),
[ADR 0009](./adr/0009-bounded-laya-d20-adjudication.md), and [ADR 0010](./adr/0010-versioned-basic-game-rules.md)
define the accepted rules. Novel Service owns shared,
immutable source-bound attribute/DC templates. Narrative Service owns private
player allocations, hard validation, dice resolution, and durable check replay.
When configured, Laya (Jev) may classify a new advanced action from a size-limited
allowlist; the fenced world-turn record freezes that decision before DeepSeek
prose. Missing/uncertain/error paths use the template check, and a lost lease or
unknown database outcome stops before prose. Existing Laya (Jev) action hints
remain a separate user-confirmed type suggestion. Neither use replaces server
validation or dice authority. The bounded adjudication exception is accepted in
[ADR 0009](./adr/0009-bounded-laya-d20-adjudication.md) as a structural private
preview; live semantic quality is
unqualified. ADR 0010 adds immutable v2 basic templates selected from bounded,
stably ordered whole-book world-rule metadata. It keeps fixed server-owned
labels/descriptions and keys, preserves v1 readers, and shares the three-claim
budget across prompt versions under a canon lock. Chapter references are
provenance only; narrative data and existing progress/hard-rule guards remain
protected. Migration 0030 requires coordinated Novel and Narrative writer
shutdown. The rest of [ADR 0001](./adr/0001-source-bound-advanced-game-rules.md)
remains in force.

Implementation entrypoints are [Novel template validation](../services/novel-service/src/domain/entities/game_rule_template.rs),
[Narrative check resolution](../services/narrative-service/src/domain/entities/game_rules.rs),
[server dice](../services/narrative-service/src/infrastructure/dice.rs),
[world-turn orchestration](../services/narrative-service/src/application/handlers/mod.rs),
and [world-turn persistence](../services/narrative-service/src/infrastructure/persistence/pg_world_turn_repo.rs).
The ADRs own the rule, adjudication, and template-version decisions.

Narrative's PostgreSQL world-state, choice, and world-turn adapters share one
private world-state row decoder. Each operation defines its SQL, locking,
and handling of missing rows.

ADR 0011 adds Novel-owned `user_world_series` definitions and
`user_novel_world_series` shelf links. Novel records the source book and
association at creation; a shared background may remain pending until a
separate explicit reader confirmation. Pending backgrounds are not returned as
Narrative settings and cannot enable shared D20 rules. Confirmation is
owner-scoped and write-once. Creation may freeze an already-ready v2 basic
template, but that snapshot is unusable for shared D20 rules until background
confirmation; a later explicit source-book generation may bind one ready
template if none exists. Narrative resolves only confirmed settings and usable
rules through HTTP, keeping the target book's independent canon. Existing
frozen sessions remain unchanged. The shared schema now has 21
declared cross-owner cascading FKs; the owner-user cascade is single-node schema
debt, not database-role isolation. Migration 0031 is additive and does not
change the existing release barriers. Migration 0032 adds Novel-owned,
shelf-scoped matching cache/claims. Optional Laya inference remains a bounded
HTTP adapter; explicit DeepSeek second opinions use a dedicated, non-Diagnostic
operation with a durable single-dispatch claim and no retry or repair. Both
paths provide suggestions only.
Fresh suggestions derive their status from their reason. Replays keep their
stored status and reason, mark the result as cached, and refresh any returned
candidate after shelf checks.
Migration 0033 permits a pending rules snapshot while preserving the immutable
source identity and allowing only a one-time bind of a ready source template.
Migration 0034 permits a null pending background and allows only a one-time
transition to a valid confirmed background.
Migration 0035 adds Novel-owned, default-off series contribution consent with a
same-owner cascading FK. Community hints aggregate current exact canonical
membership pairs directly in PostgreSQL, require recipient-only candidates and
explicit association, and dispatch no provider. There is no additional worker,
cache or cross-owner FK. [ADR 0012](./adr/0012-opt-in-community-series.md) owns
the privacy, ambiguity and qualification limits.

User Service validates fixed provider/region/plan endpoints and owns encrypted
Keys; only an unchanged preset and endpoint may reuse a stored Key. Its internal
HTTP config supplies provider identity for metrics, including plans sharing a URL.
The shared adapter preserves explicit API bases and handles documented reasoning
controls; see [LLM providers](./LLM_PROVIDERS.md).

User Service reads key-filtered billable-token aggregates through its existing
Prometheus port. Infrastructure loads the versioned offline official quote
snapshot and operator overrides; pure domain code estimates native-currency
amounts or ranges. Subscription quotes stay separate from API token rates.
No price-site HTTP dependency, account billing authority, or Diagnostic ledger
ownership is added; see [pricing boundaries](./LLM_PRICING.md).

The shared schema now contains 21 cross-owner `ON DELETE CASCADE` foreign
keys. The user and novel deletion triggers also make two exact writes into the
platform-owned erasure journal; five cross-owner trigger/routine bindings cover
those hooks and the shared row-local timestamp routine. Novel Service readiness
has exact, declared checks against platform lineage/erasure relations and the
User Service deletion trigger. Eleven historical migrations are pinned by
normalized full-file hashes; nine have executable `DO` bodies whose effects are
not claimed as semantically parsed. Migration 0002 is strictly scanned instead.
These are single-node migration/audit debt, not proof of database isolation. The static gate pins FK identities,
trigger/function/relation/access/body/definition hashes, and readiness SQL
fingerprints. It rejects undeclared additions and
stale entries; declaring new debt changes the versioned policy and remains a
blocking review decision. Removing debt requires a separately reviewed ownership migration,
deletion/lifecycle design, and recovery evidence.

## Authoritative state

PostgreSQL is authoritative for application state. Redis, provider-hosted
avatars, generated prose, and search/cache data are projections with explicit
loss or reconstruction boundaries. Optional S3 retention owns original upload
bytes. Before returning `202`, import acceptance atomically commits deterministic
chapters (or the retained-source boundary) and a PostgreSQL job; claims use
renewable leases, and restart recovery resumes from `source`, `chapters`, or
`enriched`. With S3 enabled, the claimed job reads the retained object before
provider enrichment.

At commit `a4624d44`, the import planner admitted 400- and 600-chapter
fixtures on PostgreSQL 18.6. The longest uncontended repository call replaced
existing chapters in the 400-chapter fixture. It took 10.455 seconds from the
call to its successful return.

The import writer now inserts chapters and lore chunks with bounded `UNNEST`
statements. One statement holds at most 128 chapters or 512 chunks, and at most
1 MiB of binary array payloads. The limit includes the 20-byte header of each
array. One chapter that exceeds the limit goes in a statement alone. A failed
statement rolls back the whole acceptance or replacement transaction. The
writer does not retry a batch.

The same 400-chapter fixture has 4,001 chunks. On a disposable PostgreSQL 18.6
instance, `pg_stat_statements` counted 13 writer statements per call. The
per-row writer sent 4,801. A whole acceptance call sent 19 statements instead
of 4,807, and a populated replacement sent 17 instead of 4,805.
The statement gate requires observed calls in both insert classes and exactly
400 inserted chapters and 4,001 inserted chunks before applying the 48-call cap.

The latency comparison used 200 measured calls per revision and caller, in
alternating blocks. Candidate p95 was 2.028 seconds for acceptance and 2.134
seconds for replacement. Baseline p95 was 20.443 and 22.893 seconds. The shared
host had a median load average near 80 on 12 CPUs, and CPU pressure near 90%.
Host load dominated these times. That run established the statement count
and left the latency target open.
[Batched writer measurements](https://github.com/Wisdoverse/novelworld/pull/738).

A follow-up compared the per-row writer at `1329d1bc` with the merged writer
at `9af52194`. Both ran on the same hosted Linux runner with four effective
CPUs and the same fully migrated, durable PostgreSQL 18.6 database.
Both builds used the same lockfile, Rust 1.100.0, and test profile.
The control confirmed 4,801 writer statements per old call and 13 per new call.
The new writer's statement cap rejected the old writer in the negative control.

The 120-second quiet check measured 99.33% CPU idle, zero guest steal, and
0.0053% full I/O pressure. Ten paired blocks alternated which revision ran
first. Each revision and caller contributed 200 measured calls after warm-up.
All 800 measured calls and 80 warm-ups succeeded.

| Repository call | Per-row p95 | Batched p95 | Batched / per-row | Speedup |
|---|---:|---:|---:|---:|
| Import acceptance | 1,442.493 ms | 224.997 ms | 15.60% | 6.41× |
| Populated fenced replacement | 1,467.959 ms | 243.313 ms | 16.57% | 6.03× |

Both nearest-rank p95 ratios met the 20% target. The paired block ratios
ranged from 12.71% to 16.57% for acceptance and from 15.67% to 19.50% for
replacement. Active blocks recorded zero guest steal. This comparison covers
only the registered repository calls and synthetic fixture. It supplies no
import-to-Ready, provider, or production latency evidence.
[Measurement registration](https://github.com/Wisdoverse/novelworld/issues/768).
[Hosted run](https://github.com/Wisdoverse/novelworld/actions/runs/46791989859/job/143161111235).

A renewal waiting behind a stage writer succeeded for the same active import
attempt after commit. After import completion, renewal returned `false`.
The planner rejected the separate 2,048-chapter stress fixture. The study
measured its repository calls directly.
[Measurements and reproduction steps](https://github.com/Wisdoverse/novelworld/issues/690).
[Session lock timeout and lease policy](https://github.com/Wisdoverse/novelworld/issues/670).

Chat and world turns reserve a UUID idempotency key, perform model work outside
the transaction, validate bounded output, and emit success only after the
authoritative transaction commits. Completed keys replay without another model
call. Source canon remains immutable; player actions commit to a user-owned
timeline overlay.

Agent prepares newly acquired chat turns under one lease before either
provider path starts. The acquired turn constructs both persisted messages
after the final world revision and reading-context checks.

## Failure semantics

- A required dependency failure makes the affected service not ready while its
  liveness endpoint remains available for diagnosis.
- Provider failures are bounded by timeout and retry policy; incomplete work
  must not be reported as committed success.
- Redis loss may reduce short-term recall until reconstruction but cannot erase
  committed PostgreSQL chat history.
- A failed release keeps the last promoted release manifest authoritative.
  Database migrations are forward-compatible; rollback never runs a down
  migration.
- Backup/restore is the recovery boundary for authoritative database loss. Its
  evidence and targets are defined in [`BACKUP_RESTORE.md`](./BACKUP_RESTORE.md).

Detailed operator actions belong in [`OPERATIONS.md`](./OPERATIONS.md) and must
change in the same pull request as the failure behavior they describe.

## Code boundaries

Rust services use ports and adapters with the enforced dependency matrix:

```text
domain         -> domain
application    -> application, domain
infrastructure -> infrastructure, domain
interface      -> interface, application, domain
main/lib/root  -> composition only
```

`cargo run --locked -p architecture-check -- check` parses all five runtime
packages with Rust syntax awareness, checks package and layer edges, confines
service HTTP clients to infrastructure adapters, evaluates fail-closed SQL and
known routine calls against the owner manifest, reconciles canonical
relation/view/routine/trigger/FK dependencies, and checks each runtime's static
liveness, readiness, JSON tracing, metrics, and graceful-signal hooks. Tests
nested inside a DDD layer retain layer and SQL checks; root `cfg(test)`
composition modules remain SQL-scanned but have no DDD layer assignment.
Test-only or unreachable files cannot satisfy a runtime hook.

### Backend verification contract

| Invariant | Blocking evidence | Evidence limit |
|---|---|---|
| Domain and application purity | The architecture checker follows each crate's reachable module graph, enforces the layer matrix, rejects unknown production layers, and allows only reviewed pure/orchestration crates in domain/application code. | Static source structure does not prove that a domain rule is behaviorally correct. |
| HTTP and data ownership | Cargo graph checks reject runtime-to-runtime dependencies and unreviewed local/path helpers; source checks constrain reviewed raw/non-HTTP transports and keep service HTTP clients in `infrastructure/http/`; SQL and known routine calls are resolved against the owner manifest; views and routine-call closures are checked transitively; relation/routine inventory, trigger bindings, and cross-owner FK/trigger debt must match exactly. | One PostgreSQL role/schema, 21 acknowledged cascading FKs, two lifecycle-trigger accesses, five cross-owner trigger/routine bindings, eleven full-file historical migration audit debts, strictly scanned migration 0002, and the exact readiness exceptions remain. Unknown external crates, proc-macro expansion, generated code, and runtime behavior are not exhaustively proven by source scanning. |
| External configuration | Each production runtime must contain the policy's environment-backed configuration markers; launcher validation and the production Compose smoke exercise required values. | This does not prove secret-manager integration, rotation, or every optional provider combination. |
| Liveness and readiness | Static checks require distinct handlers and local/dependency response semantics; the required Production Compose Smoke starts the topology and verifies dependency-failure transitions. | Probe presence does not prove every dependency failure mode or long-running degradation path. |
| Graceful termination | Static checks require Axum graceful shutdown wired to SIGINT and SIGTERM. Novel and Narrative join periodic workers during a shared five-second grace period starting when the supervisor observes stop. On expiry the supervisor requests cancellation of all remaining workers before it waits for them. Novel admits no new import after the signal. Paused-clock tests cover both supervisors, and local tests cover import admission and projection recovery. | Cancellation requests are cooperative. Scheduling and non-yielding workers can delay completion beyond the deadline. Callers admitted before the signal can still claim an import. In-flight imports, turns, and game-rule generation are not drained. Request drain deadlines, readiness draining, and forced termination require separate evidence. Composition-root ordering is reviewed. |
| Observability | Static checks require JSON tracing, request trace propagation, and `/metrics`; the main-branch runtime drill validates the structured log contract. Internal service clients forward the request `X-Trace-Id`; adapter tests and one smoke hop prove it. | A supported collector, dashboards, alerts, paging ownership, and cardinality budgets are not yet qualified. |
| Durable state and retry safety | Authoritative facts must live in PostgreSQL or configured object storage. A changed retried side effect must carry an idempotency/lease/non-retry contract and a failure/replay test named in its pull request. Existing turn, ingestion, and recovery suites are the scoped evidence. | No static scan can prove that every process-local value is disposable or that every external side effect is exactly-once. |
| Scale | `single-node-v1` capacity and recovery gates are the only current qualification. | Multi-replica safety, horizontal scaling, public-cloud operation, and Internet exposure are unsupported until separately measured and reviewed. |

[Worker shutdown verification](../tools/lean/WorkerShutdown.md) gives the
supervisor tests and the cancellation-order proof for #969.

The result is static structural evidence only. It does not prove database
roles/grants, long-request or background-task drain, complete upstream/SQL
timeouts, metrics collection/alerting, fault recovery, load capacity,
multi-replica correctness, horizontal scaling, or public-cloud readiness. The
supported topology remains one instance of each process in private
`single-node-v1` Compose.

The frontend follows Feature-Sliced Design:

```text
app -> pages -> widgets -> features -> entities -> shared
```

`pages`, `widgets`, `features`, and `entities` are sliced layers. Cross-layer
consumers address a slice only through its root `index.ts`/`index.tsx` public
API; no consumer reaches into another slice's `ui`, `model`, `api`, or other
private path. Imports never point upward, and same-layer slices do not depend on
one another. Relative imports are private to the current slice.

Root entry modules may only bootstrap `app`. The non-sliced `app` and `shared`
layers have the minimum composition exception for their own internal relative
imports; this does not permit bypassing a sliced-layer public API. The blocking
`pnpm lint:fsd` gate analyzes every TypeScript/TSX module under `frontend/src`
with no legacy allowlist, including tests and source-side mocks. It resolves static
and type-only imports, import types, literal dynamic imports, re-exports,
`require`/import-equals, literal Vitest/Jest module APIs (`mock`, `doMock`,
unmocking, and actual/mock loaders), aliases, and relative dependency edges. It
is a structural import check, not evidence of semantic ownership, runtime
loading, or product correctness.

Server state uses TanStack Query, client state uses Zustand, and API/SSE traffic
goes through `frontend/src/shared/api/client.ts`.

## Change rule

Preserve identity, ownership, immutable canon, server-owned spoiler bounds,
commit-before-completion, idempotent replay, and data lifecycle unless a
reviewed contract change explicitly replaces them. Do not add a queue, service,
database, cache, or orchestrator without a measured constraint that the current
design cannot meet.

A change to service boundaries, data ownership, trust boundaries, public
contracts, consistency semantics, or availability targets requires an
[architecture decision record](./adr/0000-template.md). The record must include
alternatives, rollout and rollback, and linked evidence; ordinary local design
choices remain in the pull request.

### Upload acceptance and parsing admission

The Gateway bounds all three import request bodies with two short-lived upload
permits before buffering. Novel Service separately bounds deterministic
preparation, optional source retention, and atomic database acceptance. Parsing
slots and per-owner parsing limits do not reject new uploads: accepted jobs stay
in PostgreSQL as `pending`, attempt zero, with no lease until a worker claims
them. The existing recovery loop starts pending jobs when capacity returns.
Import POST responses report `accepted`; list/status reads own current progress.

The import dispatch preflight counts character and Canon scans using their
shared chunk traversals. It borrows chapter text and keeps only per-chapter
split metadata. Character extraction and Canon each build owned source
chunks at their existing point of use. Canon keeps the same chapter number,
chunk index and source bytes for checkpoint lookup, and preserves the final
flag used when validating a chunk.

The provider-free [scan planning comparison](https://github.com/Wisdoverse/novelworld/issues/746)
uses the original preflight at `fab2be114d94` and the counting preflight in
one optimized build. It reuses the 120-chapter [multilingual fixture](https://github.com/Wisdoverse/novelworld/issues/740)
and a 6 MiB ASCII chapter. Each measurement uses 12 alternating blocks
of 20 calls per implementation per input. Input creation, parsing, and
provider work are outside the measurement. The allocation meter sums
requested allocation and reallocation bytes. A separate run uses the
standard allocator without the meter for the timing columns.

| Input | Result in both versions | Cumulative requested bytes per preflight, original → counting | Median thread CPU ms, original → counting | Median elapsed ms, original → counting |
|---|---|---:|---:|---:|
| 1,904,800-byte multilingual fixture | Accepted at 274 dispatches | 3,872,160 → 18,784 | 0.275 → 0.018 | 3.962 → 0.018 |
| 6,291,456-byte ASCII chapter | Rejected at 694 dispatches | 12,782,740 → 32,660 | 9.823 → 9.179 | 142.909 → 230.849 |

The ratio of median thread CPU times was 15× on the admitted fixture. The
elapsed samples varied with host contention. These results cover local import
preflight. Provider behavior and import-to-Ready latency have separate evidence.

The browser accepts a selection of 50 files and sends sequential requests of at
most five files and 40 MiB. Each request commits atomically; the full selection
is not one transaction. Confirmed files leave the retry list. Network failures,
5xx, or malformed confirmations leave the current batch unknown, stop later
batches, and refresh the shelf; users must inspect the shelf before resubmitting
unknown files. Batch credentials stay bound to the initiating session; a token change stops
later submissions. No browser or proxy automatically retries an upload after
an ambiguous outcome.

### Chapter boundary repair preparation

The Novel handler builds an ordered list of chapter indexes and expected boundary
counts from one Unicode scalar count per chapter. The plan applies to the current
chapter set. After each successful fenced write, the next round plans against the
repaired set. The handler retains the three-round limit, eight-segment cumulative
budget, two concurrent repairs, and admission check before writing each repair.

For the local #740 measurement, use 120 contiguous, untitled chapters. Start
each chapter at the beginning of the same string, cycle its Unicode scalars, and
take exactly 10,000 scalars, except for zero-based indexes 7, 22, 37, 52, 67, 82,
97, and 112, which take 70,000 each. The Rust string literal includes a blank
line between repetitions.

```rust
"夜雨停了。 The travelers crossed the stone bridge and watched the river below.\n\n"
```

The fixture contains 1,904,800 UTF-8 bytes. The real import-budget preflight
admits 274 of 640 planned dispatch slots, including 88 character scans, 152 canon
scans, and 34 fixed slots. The eight suspects fit the segment limit. Each expects
six boundaries and produces an 85,621-byte prompt.

Save the checksum-identified script under “Reproduce the comparison” in
[issue #740](https://github.com/Wisdoverse/novelworld/issues/740). From a
checkout containing this change and commit `3ad8a27e`, run:

```sh
python3 benchmark_chapter_boundaries.py
```

The runner compares ordered indexes, expected counts, and full prompt bytes
before timing. It uses 12 pairs of 40 preparations in one optimized process,
reverses the order in every other pair, and excludes admission checks, database
activity, and provider calls from timing.

The original-only run preceded implementation. Its median was 5.508 ms of
thread CPU time (4.900–6.635 ms block range) and 74.864 ms of elapsed time
(12.302–226.149 ms). The paired run used optimized Rust 1.95.0 on Linux x86-64
with 12 AMD EPYC 7763 vCPUs. All eight complete prompt strings matched byte for
byte.

| Time per full preparation | Baseline median (block range), ms | Candidate median (block range), ms | Baseline / candidate medians |
| --- | ---: | ---: | ---: |
| Thread CPU | 5.472 (4.623–6.525) | 2.607 (2.461–2.863) | 2.10× |
| Elapsed | 49.593 (14.326–96.355) | 20.934 (5.936–84.302) | 2.37× |

The host was heavily loaded. Individual paired CPU speedups ranged from 1.88×
to 2.28×. Individual paired elapsed speedups ranged from 0.62× to 9.86×,
with a 1.66× median, so elapsed speedup remains noisy. This measurement covers
deterministic preparation on the fixture. Provider quality, import-to-Ready
latency, and release qualification require separate evidence.
