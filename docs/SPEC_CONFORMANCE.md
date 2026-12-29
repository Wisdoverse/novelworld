# NovelWorld SPEC Conformance Ledger

Status: **H0 candidate for `private-preview-v1`**. This ledger classifies the
reviewed specification; it is not a release certificate and does not make H0
complete.

The exact reviewed [`SPEC.md`](../SPEC.md) bytes are pinned by
[`SPEC_CONFORMANCE.sha256`](./SPEC_CONFORMANCE.sha256). A normative SPEC change
must update this ledger and checksum in the same reviewed pull request.

## Dispositions

- **Verified** — current code plus deterministic tests or checked configuration
  demonstrate the structural contract. This does not imply live quality or
  release qualification.
- **Intended gap** — the requirement remains intentional, but current evidence
  is missing or contradicts complete implementation. The named horizon owns
  its acceptance gate.
- **Obsolete/corrected** — the reviewed change removed or corrected the claim.
- **Aspirational** — the behavior is outside the declared preview and has no
  current support claim.

Rows split a subsection whenever its requirements have different states. This
avoids assigning one optimistic state to a mixed clause. `MAY`, `SHOULD`, and
`OPTIONAL` language was reviewed with the release-blocking `MUST`, `MUST NOT`,
and `REQUIRED` statements even when it does not create an unconditional duty.

## Evidence index

| ID | Evidence boundary |
|---|---|
| E0 | Current envelope and gaps: [`PRODUCT_CONTRACT.md`](./PRODUCT_CONTRACT.md) and [`ROADMAP.md`](./ROADMAP.md) |
| E1 | Schema and production repository contracts: [`init.sql`](../infra/postgres/init.sql), [`0002_reading_progress_contract.sql`](../infra/postgres/migrations/0002_reading_progress_contract.sql), [`0019_share_novels_across_user_shelves.sql`](../infra/postgres/migrations/0019_share_novels_across_user_shelves.sql), [`0021_world_turn_memory_projection.sql`](../infra/postgres/migrations/0021_world_turn_memory_projection.sql), [`0024_persona_provenance.sql`](../infra/postgres/migrations/0024_persona_provenance.sql), [`0025_chat_world_revision.sql`](../infra/postgres/migrations/0025_chat_world_revision.sql), [`0030_versioned_game_rule_templates.sql`](../infra/postgres/migrations/0030_versioned_game_rule_templates.sql), [`pg_world_turn_repo.rs`](../services/narrative-service/src/infrastructure/persistence/pg_world_turn_repo.rs), [`pg_narrative_repo.rs`](../services/narrative-service/src/infrastructure/persistence/pg_narrative_repo.rs), [`pg_world_state_repo.rs`](../services/narrative-service/src/infrastructure/persistence/pg_world_state_repo.rs), [`pg_chat_repo.rs`](../services/agent-service/src/infrastructure/persistence/pg_chat_repo.rs), [`repository_contracts.rs`](../tests/integration/tests/repository_contracts.rs), [`legacy_migration.rs`](../tests/integration/tests/legacy_migration.rs) |
| E2 | Novel ingestion, validation, and progress-bounded character reads: [`handlers`](../services/novel-service/src/application/handlers/mod.rs), [`Novel HTTP contract`](../services/novel-service/src/interface/http/mod.rs), [`document.rs`](../services/novel-service/src/infrastructure/document.rs), [`character_extractor.rs`](../services/novel-service/src/domain/services/character_extractor.rs), [`novel-service tests`](../services/novel-service/src/tests.rs), and deterministic malformed-input property and regression tests (text/EPUB/PDF bytes, archive-bomb and expanded-text guards) |
| E3 | Durable chat and memory: [`agent handlers`](../services/agent-service/src/application/handlers/mod.rs), [`novel_client.rs`](../services/agent-service/src/infrastructure/http/novel_client.rs), [`memory_manager.rs`](../services/agent-service/src/domain/services/memory_manager.rs), [`pg_memory_repo.rs`](../services/agent-service/src/infrastructure/persistence/pg_memory_repo.rs), [`pg_chat_repo.rs`](../services/agent-service/src/infrastructure/persistence/pg_chat_repo.rs), [`Agent memory HTTP contract`](../services/agent-service/src/interface/http/mod.rs), [`core_reader_loop.sh`](../tests/e2e/core_reader_loop.sh) |
| E4 | Canon and player timeline: [`narrative handlers`](../services/narrative-service/src/application/handlers/mod.rs), [`narrative HTTP contract`](../services/narrative-service/src/interface/http/mod.rs), [`narrative_node.rs`](../services/narrative-service/src/domain/entities/narrative_node.rs), [`world_session.rs`](../services/narrative-service/src/domain/entities/world_session.rs), [`narrative_transition.rs`](../services/narrative-service/src/domain/services/narrative_transition.rs), [`narrative tests`](../services/narrative-service/src/tests.rs), [`TOCTOU and concurrency tests`](../services/narrative-service/src/toctou_tests.rs), [`core_reader_loop.sh`](../tests/e2e/core_reader_loop.sh) |
| E5 | Identity and authorization: [`gateway auth`](../gateway/src/auth.rs), [`user handlers`](../services/user-service/src/application/handlers/mod.rs), [`auth_flow.rs`](../tests/integration/tests/auth_flow.rs) |
| E6 | Export and erasure: [`ACCOUNT_EXPORT.md`](./ACCOUNT_EXPORT.md), [`DATA_RETENTION.md`](./DATA_RETENTION.md), [`account_export.rs`](../tests/integration/tests/account_export.rs), [`auth_flow.rs`](../tests/integration/tests/auth_flow.rs) |
| E7 | Browser contract: [`client.ts`](../frontend/src/shared/api/client.ts), [`client.test.ts`](../frontend/src/shared/api/client.test.ts), [`queryClient.ts`](../frontend/src/shared/api/queryClient.ts), [`novel api`](../frontend/src/entities/novel/api.ts), [`novel api tests`](../frontend/src/entities/novel/api.test.ts), [`ShelfPage.test.tsx`](../frontend/src/pages/shelf/ui/ShelfPage.test.tsx), [`readerIdentityScope.ts`](../frontend/src/shared/lib/readerIdentityScope.ts), [`readerIdentityScope.test.ts`](../frontend/src/shared/lib/readerIdentityScope.test.ts), [`narrative api tests`](../frontend/src/entities/narrative/api.test.ts), [`CharactersPage.test.tsx`](../frontend/src/pages/characters/ui/CharactersPage.test.tsx), [`ReaderPage.test.tsx`](../frontend/src/pages/reader/ui/ReaderPage.test.tsx), [`BranchChoice.test.tsx`](../frontend/src/widgets/branch-choice/ui/BranchChoice.test.tsx), [`ChatPanel.test.tsx`](../frontend/src/widgets/chat-panel/ui/ChatPanel.test.tsx), [`WorldDashboard.tsx`](../frontend/src/widgets/world-dashboard/ui/WorldDashboard.tsx), [`WorldDashboard.test.tsx`](../frontend/src/widgets/world-dashboard/ui/WorldDashboard.test.tsx), [`worldTurnStorage.ts`](../frontend/src/shared/lib/worldTurnStorage.ts), [`useAuthStore.test.ts`](../frontend/src/features/auth/model/useAuthStore.test.ts), [`reflow.spec.ts`](../frontend/e2e/reflow.spec.ts), [`globals.css`](../frontend/src/app/styles/globals.css) |
| E8 | Runtime and security configuration: [`ci.yml`](../.github/workflows/ci.yml), [`docker-compose.yml`](../docker-compose.yml), [`nginx.conf`](../infra/nginx/nginx.conf), [`LLM telemetry`](../crates/llm-client/src/telemetry.rs), [`LLM budget verifier tests`](../tools/llm-budget/test_verify.py), [`THREAT_MODEL.md`](./THREAT_MODEL.md), [`bad_release_drill.sh`](../tests/e2e/bad_release_drill.sh), [`release.sh`](../infra/docker/release.sh), [`release_state_drill.sh`](../tests/e2e/release_state_drill.sh) |
| E9 | Backup, restore, lineage, and erasure replay: [`BACKUP_RESTORE.md`](./BACKUP_RESTORE.md), [`0016_erasure_records.sql`](../infra/postgres/migrations/0016_erasure_records.sql), [`backup.sh`](../infra/backup/backup.sh), [`restore.sh`](../infra/backup/restore.sh), [`backup_restore.rs`](../tests/integration/tests/backup_restore.rs), [`backup_restore_drill.sh`](../tests/e2e/backup_restore_drill.sh) |
| E10 | Gateway error normalization: [`proxy.rs`](../gateway/src/proxy.rs) (`NORMALIZED_ERROR_RESPONSES` and the pinned-contract tests) |
| E11 | Supply-chain gates: [`audit.toml`](../.cargo/audit.toml), the root [`Cargo.lock`](../Cargo.lock), the desktop [`Cargo.lock`](../frontend/src-tauri/Cargo.lock), the frontend [`pnpm-lock.yaml`](../frontend/pnpm-lock.yaml), [`dependabot.yml`](../.github/dependabot.yml), [`.gitleaks.toml`](../.gitleaks.toml), [`deny.toml`](../deny.toml), [`scan-images.sh`](../infra/security/scan-images.sh), [`generate-sboms.sh`](../infra/security/generate-sboms.sh), the direct `cargo-audit`, production `pnpm audit`, `gitleaks`, `cargo-deny`, and trivy CI steps, and the Dependency Policy in [`SECURITY.md`](../SECURITY.md) |
| E12 | Sanitized DeepSeek v4 Flash baseline: [`deepseek-v4-flash-live-baseline.json`](./evidence/deepseek-v4-flash-live-baseline.json) and the isolated [`live_deepseek_journey.py`](../tests/e2e/live_deepseek_journey.py) runner; raw metrics remain private and hash-bound |

## README claim coverage

The detailed dispositions live in the product claim ledger in
[`PRODUCT_CONTRACT.md`](./PRODUCT_CONTRACT.md#product-claim-ledger). This table
proves that every core README promise has an owner rather than duplicating its
state in two places.

| README promise | Product-contract row or boundary |
|---|---|
| Import and analyze a supported book | One-click import; canonical model and relationship graph |
| Create source-grounded character agents | Character personality and authentic voice |
| Generate portraits | Generated portrait for every character |
| Resume conversations | Four-layer memory continuity; retry/restart behavior |
| Make choices and reshape the story | Branching and open-world action |
| Enter as an original player | Branching and open-world action; canonical-character identity |
| Bound future source context | No spoilers |
| Export/delete owned state | Complete export and deletion |
| One-click private deployment and setup | Current deployment envelope and operator responsibility boundary |

## Normative clause ledger

| SPEC clause and exact scope | State | Owner | Evidence or decision |
|---|---|---|---|
| Normative Language — document every implementation-defined selection | Verified | H0 | E0 and the selections below |
| Language slices (H4 issue #173) — ingestion, generated narrative, UI locale | Verified | H4 | Declared slices with evidence: SC chapter splitting (novel-service test_chapter_split fixtures), EN chapter splitting (test_chapter_split_english_headers), SC + EN lore retrieval fixtures, generated narrative requires Chinese with English rejected fail-closed (node_detector `validate_detection(&english)` is_err; `validate_player_chapter("English only")` is_err), UI defaults to English (`lang=en` in index.html) with complete English/zh-CN catalogs, a persistent accessible selector, reactive document metadata and local formatting, and safe fallback for invalid or blocked browser storage (i18n unit tests and built-browser localization checks); UI locale does not change novel content or generation language. Evidence is structural/automated only — representative live-provider language quality remains the recorded H2/H3 gap (QUALIFICATION_POLICY) |
| §4.1.1 — bcrypt cost at least 12 | Verified | H2 | E5 |
| §4.1.5 — required long-term and optional permanent search embeddings | Intended gap | H3 | E0, E3; long-term promotion writes only correctly dimensioned embeddings. Journey-fact ingress intentionally makes zero embedding calls and remains directly retrievable without a vector; durable optional permanent enrichment, live semantic/provider quality, and retrieval relevance remain gaps |
| §4.1.6 — chat-turn status, lease, failure, and completion fields agree | Verified | H3, H5 | E1, E3 |
| §4.2 — UUID v4 by default, the namespaced journey-memory UUID v5 exception, UTC `TIMESTAMPTZ`, and case-insensitive character deduplication | Verified | H1, H2, H3 | E1, E2, E3, E4; the client world-turn key remains UUID v4 while its private projection ID is deterministically derived under a fixed UUID v5 namespace, so the client-selected turn UUID is not reused as a memory primary key |
| §5.1 — accepted formats, byte limits, validation, optional retention, and pending record | Verified | H1 | E0, E2 |
| §4.1.11/§5.1/§12.3 — import-created progress metadata and schema-aware replay of migration 0002 | Verified | H1 | Read-only aggregate inventory found one progress row with no effective chapter within the advertised count; migration 0002 preserves non-ready bootstrap progress, fails for ready or missing-status novels without an effective chapter, and normalizes only against existing chapters. E1 local PostgreSQL regression verifies replay and row preservation; required CI evidence is tracked by Issue #424. |
| §12.3 — migration 0019 first-adoption uploader-shelf backfill and replay | Verified | H1 | The migration records pre-existing `user_novels` presence transaction-locally under the `novels` lock; only a previously absent relation enables backfill. E1 local PostgreSQL regression: `legacy_schema_upgrade_is_lossless_and_replay_safe` verifies initial backfill; `full_migration_replay_preserves_incomplete_progress_and_terminal_imports` verifies detached and empty shelves during repeated full replay; required CI evidence is tracked by Issue #424. |
| §5.1 — accepted imports recoverable after process death from committed `source`, `chapters`, or `enriched` stages; a `source`-stage job replays its retained object to rebuild chapters | Verified | H1 | E1, E2; durable jobs, leases, and startup recovery landed in PR #116, the retained-object replay slice (#125) reads the object through the `SourceFileStorage` port before any provider call, and a live kill drill at the `source` boundary passes in required CI ([PR #135](https://github.com/Wisdoverse/novelworld/pull/135)) |
| §5.2 — current parsing stages reach `ready` or store a terminal parse error | Verified | H1 | E2 |
| §5.2 — interruption recovery, fenced attempts, and reclaim of pending or expired jobs | Verified | H1 | E1, E2; attempt-fenced claims, lease reclaim, and replay-safe backfill landed in PR #116; the source-stage chapter replacement follows the same `(novel_id, attempt)` fence (#125) |
| §5.2 — chapter-boundary repair checks the full planned import budget before replacing chapters and lore chunks | Verified | H1 | E1 and E2. The [PostgreSQL import regression](../tests/integration/tests/repository_contracts.rs) exercises the production handler with synthetic boundary responses. An over-budget candidate preserves the accepted chapter and chunk rows and records `processing_budget_exceeded`. An in-budget candidate replaces them |
| §5.2 — provider calls across attempts stay inside the approved `import-provider-budget-v1` policy; ceiling jobs terminate with `budget_exhausted` and are never reclaimed | Verified | H1 | E1, E2; `claim_import` refuses the (ceiling+1)-th claim and terminally marks the job in one transaction, recovery excludes it, the retry endpoint surfaces the re-upload guidance without a provider call, and the kill drill asserts its forced attempts stay inside the ceiling (#129) |
| §5.3 — non-empty, sequential chapters | Verified | H1 | E2 |
| §5.3 — specified boundary heuristics and LLM fallback | Intended gap | H1 | The [parser](../services/novel-service/src/domain/services/novel_parser.rs#L15-L57) tries Chinese headings, then English headings, numbered-dot headings, and bracketed headings. It uses the first rule with at least two matches. It retains trimmed sections strictly longer than 100 Unicode scalars. Without two matches for any rule, it slices deterministically every 3,000 scalars. The [import gate](../services/novel-service/src/domain/entities/chapter.rs#L47-L54) requires a nonempty chapter list, consecutive numbering, and content that is nonempty after trimming. The [parser properties and Lean model](../tools/lean/ChapterSplit.md) record the exercised behavior and proof limits. |
| §5.4 — structured character output validation and case-insensitive merge | Verified | H1 | E2 |
| §5.4 — at most 50 characters per novel | Verified | H1 | E2; the merged extraction truncates to the 50 most prominent characters with deterministic ordering, and unit tests cover the cap and prominence retention |
| §5.4 — extract at least all characters who appear in more than one chapter | Intended gap | H1 | E2 covers the full-text chunk scan and case-insensitive alias merge; whether live extraction actually recovers every multi-chapter character remains quality-gated |
| §5.5 — world-summary persistence and non-empty validation | Verified | H1 | E2; enrichment commits the summary atomically with the chapter count |
| §5.5 — world summary covers setting, major factions, core conflict, and unique world rules | Intended gap | H1, H3 | E2; the base prompt requests source-supported dimensions and preservation of attribution, conditions, negation and uncertainty. Live coverage and summary faithfulness remain unverified. Prompt tests prove request wiring only |
| §5.5 — 2,000-character world-summary maximum | Verified | H1 | E2; validate_extraction rejects longer summaries and unit tests cover the exact boundary |
| §5.6 — bounded, schema-valid node candidates, persistence, and 2–3 choices | Verified | H1, H4 | E2, E4; only Simplified Chinese is in the current generated path |
| §5.7 — bounded avatar projection and failure isolation | Verified | H1 | E0, E2; generation is capped at 30 characters per import and six concurrent provider requests across the service, while provider failure remains non-authoritative and cannot block import readiness |
| §5.8 — extraction quality gates per supported positive slice (coverage, precision/hallucination, chronology, provenance, anti-vacuity, deterministic recorded evaluation) | Intended gap | H1 | E0, E2, E12; the [`extraction-quality-v1`](./EXTRACTION_QUALITY.md) policy is approved, and its corpus and evaluator landed as [`tools/h1-eval`](../tools/h1-eval/): recorded mode proves the structural gate, corpus/rubric integrity, and calibration self-consistency in CI, and live mode enforces the versioned thresholds fail-closed. DeepSeek v4 Flash failed 5/6 final-SHA live slices, including three direct quality misses and two judge-contract failures, so no provider/model has passed |
| §6.1 — complete persona, world, progress, identity, and deviation prompt | Intended gap | H3 | E0, E3; at exact full-book progress, whole-novel aliases, role, description, personality, background, speaking style, the exact non-empty, at-most-2,000-character world summary, and a bounded requested-character projection of source-validated immutable Canon v1 goals and relationships enter the provider prompt only as bounded JSON-quoted data. Canon grounding is loaded only for an acquired turn through authenticated Novel HTTP; Novel rechecks owned exact-full progress after Canon I/O, Agent strictly validates the response, and later committed per-reader world state takes precedence. Missing, malformed, wrong-scope, or marker-mismatched full-book context fails before provider work. The chapter-excerpt path has a separate source contract. Syntactic inertness is not a semantic injection guarantee; representative live prompt quality remains a gap |
| §6.1/§15 — progress-bounded public persona and Agent admission | Verified | H3 | E2, E3, E7; partial reads require a canonical name proven in the first-appearance chapter. At a saved mid-book chapter of a Ready novel, Novel can authorize a self reader to chat from a bounded excerpt containing that name. [ADR 0015](./adr/0015-chapter-evidence-chat.md) records the source contract and recovery rules. Alias-only evidence cannot authorize the canonical name. Full persona and `world_summary` share the exact `persona_source_chapter_high_water`; `system_prompt` is absent in every public state, and all list/detail responses are `private, no-store`. The legacy public relationship endpoint returns an empty list until the owned novel is Ready at exact full progress, then preserves the existing graph shape only if a final persisted-progress recheck after relationship I/O still matches; all relationship responses are also `private, no-store`. For an acquired turn at that same exact-full boundary, Agent obtains only the requested character's bounded goals and relationships from immutable Canon v1, rejects malformed or mis-scoped responses, strips routing IDs from the prompt projection, and makes committed per-reader state authoritative over source history. Agent independently requires a non-empty summary of at most 2,000 characters and a marker equal to its final persisted progress snapshot; old or malformed Novel responses fail closed. Reclaimed turns require the latest validated marker to equal the persisted marker before prompt/provider work. Pre-contract unmarked turns and derived Mid/Long rows remain exportable/deletable but are excluded from online history, prompt composition, source-window summaries, direct/semantic retrieval, and completed replay. The browser rebuilds an explicit allowlist and re-derives selected objects by id after query changes as a race fence; it is not an authorization boundary. E12 predates this prompt contract; the separate source-v1 row covers progressive relationship reads. Export-wide spoiler safety, H1 extraction quality, live goal/relationship/world-summary quality, and H4 release qualification remain open |
| §10.2/§15 — source-v1 relationship read projection | Verified | H3 | E2, E7; [Canon context tests](../services/novel-service/src/domain/services/canon_story_context.rs), [PostgreSQL/HTTP tests](../services/novel-service/tests/world_source_http.rs), and [browser tests](../frontend/e2e/source-relationships.spec.ts) cover owned Ready state, pinned model 1, all-citation visibility, exact source excerpts, lexical endpoint names, bounded fields, independent reader progress, and final progress recheck. The browser scopes queries by principal/novel/progress and hides the view during unreliable progress. Both locales retain source text and fixed chapter links. The source relationship read uses the existing schema and makes no provider call. The legacy graph keeps its original shape. First extracted facts do not prove relationship evolution, private world state, live semantic quality, or H3/H4 qualification. See [ADR 0014](./adr/0014-source-cited-relationships.md) |
| §6.1 — voice, identity, memory, and anti-spoiler prompt instructions | Intended gap | H3, H4 | E0, E3; prompt wording is not a behavioral guarantee |
| §6.2.3 — embedded long-term records and semantic retrieval | Intended gap | H3 | E0, E3; the production mid-summary path requires every actual source chat row to carry valid bounded persona provenance, persists their maximum marker, and promotes that exact marker to Long. Direct and semantic prompt consumers recheck a non-null marker no later than both the row chapter and current progress, so pre-contract unmarked Mid/Long rows remain exportable/deletable but stay offline. Live relevance and lifecycle quality remain unqualified |
| §6.2.4 — durable direct permanent retrieval plus optional embedding and no maintenance eviction | Intended gap | H3 | E0, E3, E4; deterministic tests cover authenticated fact-first insertion, exact replay, mismatch rejection, zero-call independence from slow embedding, restart and chapter scope, fixed UUIDv5, de-duplication, explicit witness filtering, strict counts/shapes, independent journey/legacy candidate buckets, whole-entry budget, and causal display order. Direct and semantic prompt paths admit journey facts only for a persisted `self` identity snapshot. Character mode omits mid/long/permanent/semantic memory and projection because those rows lack durable reader-identity provenance, keeping only exact same-character recent chat backed by persona-proven completed turns. Pre-contract/unmarked chat and Mid/Long rows are retained for export and lifecycle deletion but excluded from every online identity mode. First-adoption migration terminal-skips unverifiable pre-contract completed turns and retains old memory rows; both paths quarantine the former permanent/importance-7/UUID-v4 producer class, which can hide a legitimate legacy row in that narrow class. Permanent semantic enrichment, historical fact backfill, continuous late-compensation selection, and live lifecycle value remain unqualified |
| §6.2.4/§7.6 — committed-world-turn projection reaches durable `saved`/`skipped`, while `pending` replay/recovery compensates | Verified | H3, H4 | E1, E3, E4; readiness verifies exact columns, constraints, and the one-unresolved-turn unique authority slot. A new row starts `pending`; another key for the same user+novel cannot advance until explicit-witness `saved` or conclusive `skipped`. Same-key replay and Narrative's bounded durably rotating scan reuse one identity/source-visibility progress snapshot before and after the deterministic UUIDv5 Agent write, followed by terminal CAS; terminal replay avoids Agent, while scan rotation prevents an unresolved batch from starving later rows. Source-high-water, identity, and visibility races after commit preserve `pending` and return a content-free unknown/conflict. The Narrative handler test covers all 125 three-pass prefixes and two subsequent healthy scans per prefix, including lost acknowledgements after a fact write. It uses test doubles for Agent and the repository |
| §6.2.4 — account/novel deletion erases permanent memory | Verified | H2, H5 | E6 |
| §6.4 — bounded four-layer prompt composition, explicit character visibility, current-progress recheck, and total prompt budget | Intended gap | H3, H4 | E0, E3, E4; deterministic tests cover source bounds, de-duplication, fail-closed aggregate size, and exact bounded world-summary carriage in streaming and non-streaming prompts. The `memory lifecycle context selected` marker counts Long entries that survive filtering and the 4,000-character semantic JSON limit. A truncated first entry keeps its layer. The `permanent` field counts only retained direct Permanent entries. The counts show prompt inclusion. Semantic quality and journey completion require separate evidence. They also cover selection of the latest four directly targeted `converse`/`ally`/`oppose` actions from a bounded 100-turn journal scan, independent Narrative/Agent action kind+target rejection, and producer/Agent-consumer event exclusion unless its actor list names the character. The provider prompt is a tested allowlist: choices, unscoped threads, player name/location, routing UUIDs, and technical metadata are excluded; the progress-authorized world summary plus character-specific state/actions/events remain. All derived context is omitted when its source high-water is absent or exceeds rewound progress. Inferred visibility and visibility beyond that scan are unsupported outside `h4-journey-qualification-v1`, not H4-v1 release blockers; judged live relevance and lifecycle evidence remain gaps |
| §6.5 — idempotency key, fencing, commit-before-done, replay, and failure semantics | Verified | H3, H5 | E1, E3, E4; every new claim stores a 32-byte V4 world revision before provider work, failed/expired same-key reclaim refreshes it, and both streaming and non-streaming paths re-read after generation. A changed or unavailable revision records a failed attempt with zero committed messages and no `done`; exact completed replay remains provider-free. The final Narrative read and Agent commit are separate transactions, so no cross-service linearizability claim is made |
| §7.1 — exact committed replay or per-user first-writer node presentation with final eligibility recheck | Verified | H4 | E1, E4; runtime branch prompts contain Player/world/mode context, so canonical-source and divergent nodes are both user-owned. Deterministic tests prove two users receive distinct nodes/provider calls without private prompt crossover; uncommitted legacy shared nodes fail closed while committed ones replay without provider work; cache/provider races with Player sealing, a concurrent choice, or open-world entry return no unusable options. PostgreSQL concurrency evidence proves competing/repeated saves reload one immutable durable id/options/created-at tuple |
| §7.2 — exact same-index choice replay, different-index conflict, sealed Player checkpoint, and atomic choice/world/chapter persistence while source remains immutable | Verified | H4 | E1, E4, E7; the natural `(user_id, node_id)` key is checked before generation and under the competing world-state lock. A new choice must match the deterministic world-state fingerprint used for generation and advance strictly beyond the latest choice chapter; stale/same-or-earlier drafts conflict with no partial rows, while exact replay bypasses new-choice guards. Different Player checkpoints race to one winner, choice/open-world races admit only valid serializations, later choices cannot exceed the sealed checkpoint, and every new choice after open-world entry conflicts |
| §7.3 — persist consequence and complete choice-origin player chapter | Verified | H4 | E1, E4; a choice-origin projection atomically replaces an older same-chapter continuation, a mismatched choice projection rolls back the transaction, and legacy exact replay rebuilds missing/continuation prose from immutable canon, the anchor, and committed consequence without another provider call |
| §7.3 — ordinary branch consequence retries rejected transitions up to three generations | Verified | H4 | E4; `ordinary_choice_retries_only_rejected_transitions` runs 19 scripts through the choice handler and real parser with in-memory ports. It checks prompt bytes, seven single commits and exact replays, and twelve failures without writes. Transport errors and oversized responses stop generation. The single-attempt and four-attempt mutations fail this property. The test does not cover PostgreSQL, live providers, or open-world turns |
| §7.3 — live output consistently meets tone and 100–400-word prompt constraints | Intended gap | H4 | E0; no qualified live journey corpus proves model compliance |
| §7.4 — no canonical fallback after divergence; player-scoped idempotent chapters/nodes | Verified | H4 | E1, E4 |
| §7.5 — atomic per-reader world-state mutation with character UUID keys, state-fingerprint fencing, and monotonic choice chapters | Verified | H4 | E1, E4 |
| §7.6 — immutable canon plus append-only player timeline and provenance | Verified | H1, H4 | E1, E4 |
| §7.7 — immutable prompt-versioned basic rules, fixed server vocabulary, bounded whole-book `world_rules` selection, provenance-only v2 citations, preserved progress guards, and shared three-claim canon budget | Intended gap | H4 | Source and offline checks only; no paid run or semantic-quality qualification is claimed. Migration 0030 and its compatibility barrier require rollout evidence before the new runtime contract is considered deployed |
| §7.8 — private series association, explicitly confirmed shared background, deferred immutable source snapshot, isolated target canon/player state, and frozen bindings | Structural preview; qualification pending | H4 | Series membership may be created before the shared background is confirmed. While background is pending, Novel returns no Narrative setting and does not expose shared D20 rules; a separate owner-scoped reader confirmation sets one valid background exactly once. Reader-requested source-book and pending-series drafts reuse saved LLM summary, whole-book Canon setting facts and relationships; the series draft checks every confirmed Ready member (at most 16), reports membership, and fails rather than silently omit missing extraction. Both are owner-scoped, bounded, read-only, and never confirm or dispatch a provider request automatically. They are editable overviews; later plot details require reader review, and target-book Canon owns per-book changes. Confirmed background is frozen with bound profiles/sessions, source and target Canon remain separate, and player state is not shared. The pending-background implementation's local checks, CI, deployment and representative series quality are recorded separately when available; previous evidence for [#426](https://github.com/Wisdoverse/novelworld/issues/426), [#438](https://github.com/Wisdoverse/novelworld/issues/438), [#440](https://github.com/Wisdoverse/novelworld/issues/440), and [#442](https://github.com/Wisdoverse/novelworld/issues/442) does not itself qualify this new transition. Migration 0034 permits null background followed only by one valid confirmation; see [ADR 0011](./adr/0011-confirmed-series-worlds.md) |
| §7.8 — opt-in community grouping hints, withdrawal, exact identities and private candidate output | Structural preview; qualification pending | H4 | Novel owns default-off contribution consent and direct current-membership aggregation. Minimum distinct-account support excludes the requester; conflict, overflow, unsupported series members and competing candidates abstain. Source and local PostgreSQL/browser tests are entrypoints in [ADR 0012](./adr/0012-opt-in-community-series.md). Required CI, merge, deployed behavior, recommendation quality and abuse/scale acceptance remain separate and are not implied by this structural implementation |
| §7.6 — durable original player, validated world turns, commit-before-prose, ordered continuation, and same-key browser recovery | Verified | H4 | E1, E4, E7; the first committed open-world entry context is first-writer-wins and later valid starts resume it. The current single-timeline prompt receives the last four committed actions and bounded narrative endings, thread actions require an open target, and v1 committed transitions remain replayable. Player/world reads, new turns, replays and final choice/node responses recheck server progress; a rewind below source high-water returns content-free `reading_progress_behind_world`, while effective chapters safely return immutable canon with `generated=false` and recheck after in-flight generation. The browser synchronously replaces cached generated prose with canon and refetches on progress change. Ambiguous delivery/lease/projection outcomes retain the original idempotency key; terminal POST includes `saved`/`skipped`, while older response shapes confirm the journal. With writable `sessionStorage`, a bounded per-user-and-novel record restores the same action/key across a same-tab reload and locks every editable control. If storage is blocked, the stable server view returns only a same-session, semantically valid `in_progress` action/key and the browser requires explicit replay; a committed `pending` journal entry remains authoritative. Confirmed principal transitions synchronously clear private query/chat state; delayed old-principal mutation results only invalidate/refetch active current-principal truth and cannot cache their response. Successful authentication keeps the confirmed principal's recovery keys and removes other principals'; logout, successful account deletion, missing credentials, or confirmed `401`/`403` clears private cache and all recovery keys. Transient auth/deletion failure retains them. Successful shelf removal clears only the current user+novel key; failed removal retains it, and unrelated storage remains untouched. Expired-lease supersession and cross-device recovery remain outside this guarantee |
| §7.6 — per-reader time, selected character actions, and event-linked attributes | Verified | H4 | E4, E7; a new committed world turn advances only its reader's world time by one, stamps eligible canon progression, and keeps exact-key replay stable. One generation selects at most four living characters; successful v4 transitions require only those actors and fill missing events from frozen canon events/goals where available. Failed advanced checks retain only neutral player failure and source-backed character continuation events, without player mutations. Advanced initial allocation is saved separately from evolving scores; a bounded player-event-linked score change feeds the next server-owned check. The reader shows the full latest narrative once and links to it from the journal. Local domain and UI tests support structure; representative provider agency, causal prose, and screen-reader quality remain unqualified |
| §7.6 — branch, chapter, chat, journal, and world-turn consumers form one live-quality causal system | Intended gap | H4 | E0, E3, E4, E7, E12; before open-world entry, Narrative selects at most the latest four committed transition-event summaries that explicitly name the requested character and fit its final reading-progress snapshot. The version-3 internal envelope retains only the requested user/novel/character scope plus requested-actor provenance and excludes choice text, generated consequence/rendered prose, location, relationship, thread, and non-scope node/choice/world-turn identifiers; Agent independently validates scope, ordering, exact high-water, size, and actor provenance, then projects only source chapter plus summary into self-mode chat, so no UUID reaches the provider prompt. Version 2 retains the prior world-only shape, V3 remains revision-free for old consumers, and V4 returns a required 32-byte `WorldState` fingerprint with both context families from one repeatable-read Narrative snapshot. Agent persists that revision before provider work and rejects a stale post-provider re-read with zero messages; unsupported old producers fail before claim/provider work. After open-world entry, directly targeted actions and independently validated explicit-actor events remain the character context. A canonical source high-water suppresses derived context after a reading rewind, and the UI distinguishes decisions/actions from generated projections. The final cross-service read/commit micro-window is not linearizable. E12 proves branch-to-chat visibility, exact world revision, 12 ordered world turns, bounded direct-action visibility, restart replay, export, and deletion in one live DeepSeek run. `h4-journey-qualification-v1` now pre-approves the final same-cohort denominators, explicitly listed hostile-input checks, release-upgrade/pending-recovery evidence, reducer/race gates, and human gates. H1 still fails; final-SHA H3 same-provider calibration passed, but the new judged cohort, release-upgrade, continuous-window recovery, and manual/non-author accessibility evidence remain gaps |
| §8.1/§8.2 — character-identity agency boundary defined and qualified | Intended gap | H4 | The current structural candidate rejects character identity at every Player/open-world handler before provider or write side effects, returns choices-only WorldState before high-water evaluation, and fences chat on the persisted claim: character turns receive only an opaque V4 causal revision and never receive or inject Player branch/world context, even after a concurrent switch to self, and exact-character history is filtered in PostgreSQL before pagination. Character mode omits unprovenanced mid/long/permanent/semantic memory and derived projection; pre-contract/unmarked chat is retained for export and lifecycle deletion but excluded from history, prompts, counts, and replay in both identity modes. Prior self-mode Player/world state survives identity switches, and character mode permits only exact read/replay of a branch result already committed in self mode—never a new or cached-node perspective, node, or choice. Existing repository/export/browser evidence also keeps identity same-novel, portable, and separate from canon. A pre-contract alias-only identity may remain readable at full completion but returns a typed conflict after rewind; new alias-only identities cannot be selected, and the browser can explicitly reset the legacy state to self without a GET-side rewrite. `h4-journey-qualification-v1` requires one bounded live compatibility smoke; durable node identity provenance, general cross-service identity revision, and arbitrary concurrent or long-lived switching are explicitly unsupported outside H4-v1 rather than release blockers |
| §8.2 — same-novel character identity and no same-character conversation | Verified | H4 | E1, E3 |
| §8.2 — self-mode choices preserve canonical-character agency | Verified | H4 | E4 |
| §9.1 — setup-gated registration, password validation, bcrypt, and token issuance | Verified | H2 | E5 |
| §9.1 — RFC 5321 email-address validation | Verified | H2 | E5; `is_valid_email` implements the RFC 5321 §4.1.2 mailbox grammar — dot-string and quoted-string local parts (with quoted-pairs), LDH domain labels (1–63 octets, no edge hyphens), or IPv4/IPv6 address literals — with the §4.5.3.1 limits (local ≤ 64, domain ≤ 255, total ≤ 254 octets) and an ASCII-only gate applied to the raw input before the whole-address lowercase normalization, so no Unicode case fold slips through; tests pin each grammar branch, every boundary, and an independently restated atext set; validation is syntactic only (no MX/delivery check — not required); dotless domains are accepted, the RFC 5321 general-address-literal (unknown standardized tags) is rejected as unsupported, and legacy accounts registered under the old check still log in because §9.2 does not re-validate |
| §9.2 — case-insensitive login, bcrypt verification, sign-in time, and tokens | Verified | H2 | E5 |
| §9.3 — HS256 access token and single-use refresh rotation | Verified | H2 | E5 |
| §9.4 — authenticated routes, refresh-token-authenticated logout, owner isolation, and invalid-token 401 | Verified | H2 | E5 plus the executable gateway route/resource authorization matrix: the exception set is pinned exactly, including `POST /api/auth/logout`, which consumes the opaque refresh token from its body so an expired access JWT does not prevent revocation; every protected family is checked behaviorally (missing/garbage token 401, valid token passes) against the real router; public-profile authorization testing remains an H2 gate |
| §9.4 — administrator cross-user resource access | Obsolete/corrected | H2 | Removed: downstream services enforce acting-user ownership and do not consume the injected role as an authorization bypass |
| §10.8 — scoped, bounded, ordered, secret-free, terminal-record account export | Verified | H2, H5 | E6 |
| §10.1 — fixed regional API/plan presets and credential isolation | Verified | H2 | `RuntimeLlmConfig` endpoint/key-isolation tests, shared transport request tests, Settings unit tests and `llm-providers.spec.ts` establish offline configuration and browser behavior. Internal provider metadata preserves plan labels; new model IDs do not establish live provider qualification or subscription eligibility. See [provider limits](./LLM_PROVIDERS.md) |
| §10.9 — every error uses the common JSON envelope | Verified | H2 | E8, E10; the gateway normalization table pins every mapped upstream status to the stable error envelope and is tested exhaustively against an independently pinned contract (drift fails the build), with unmapped fallbacks (server → `internal_error`, client → `request_error`) and Retry-After/WWW-Authenticate forwarding; every client/server upstream response flows through this normalization — already-stable envelopes pass through byte-identical — so the public API never returns a non-envelope error body; gateway-generated errors call the same envelope helper; downstream services' own named error branches remain spot-checked, and their non-envelope bodies are rewritten at the gateway; at the nginx edge, gateway-down 502/503/504 serve the same envelope — 502 verified end to end by the bad-release drill in required CI ([PR #135](https://github.com/Wisdoverse/novelworld/pull/135); stop/start with security headers intact), 503/504 are mapped by the same config but not exercised, and mid-stream SSE failures are out of scope because response headers are already sent |
| §11.1 — local `.env` configuration is permitted | Verified | H0 | E0 and the checked-in startup paths |
| §11.2 — supported authentication expiry settings | Verified | H2 | `services/user-service/src/main.rs` reads both AUTH expiry variables; Compose forwards them and `.env.example` documents their defaults. This is configuration evidence, not session-lifetime qualification |
| §11.2 — fixed private-preview memory, input and extraction policies | Verified | H1, H3 | Durable summaries use ten turns/twenty paired messages (`summary_window.rs`, `pg_chat_repo.rs`); Redis retains fifty projected messages; `MemoryManager` selects at most ten recent messages, five Mid entries and five semantic results. Document parsing, upload handlers and character extraction retain their fixed 10 MiB/20 MiB/5 MiB/fifty-character caps. These bounds are not environment settings and do not impose a stored Mid-memory row cap |
| §11.2 — proposed memory, upload and extraction environment controls | Aspirational | H3, H5 | The nine proposed variables are unimplemented and have no effect in private-preview-v1. Their proposed defaults remain future guidance. The current profile selects fixed protocol and safety/cost bounds; configuration extensions require their own source and lifecycle review |
| §12.1 — required PostgreSQL extensions | Verified | H1 | E1 |
| §12.2 — required indexes | Verified | H1 | E1 |
| §12.3 — versioned migrations, replay safety, initial application, and schema-version barriers | Verified | H1, H5 | E1, E8; migrations 0021, 0024, 0025, 0030, and 0036 are explicit transactional, replay-safe application-semantic barriers. PostgreSQL 18 contracts prove lossless preservation of legacy rows, new-protocol replay, exact readiness constraints, and fail-closed detection of weakened constraints. Release tooling stops old Narrative before exposing the candidate client, pins the gate to a retryable world-action `5xx`, then stops old Novel and drains Agent before writing the durable exact-target marker and migrating. Outside Diagnostic mode, marked restore rolls the exact target forward. A failed Git status aborts both deployment paths at either checkout guard. Finalization fails with the marker intact if syncing promotion fails. If syncing the unlink fails, the visible marker is gone and the promoted manifests have already been synced. The offline drill exercises both final-sync recovery cases using the exact observed marker and promoted pair. Adoption requires all eight barriers; upgrade, marked restore, and rollback reject a backwards crossing, so the supported managed Docker path cannot revive a pre-0024 Agent or Novel or a pre-0025 Agent or an old Novel writer after 0030, or a pre-0036 Narrative writer, or a pre-0037 migration bundle that cannot replay a zero-cost Diagnostic receipt, or a pre-0038 Narrative that reports unready against the strict world-turn completion check, or a pre-0039 Narrative that reports unready against the strict choice checks, without a separately approved compatibility procedure. Migration 0037 is a Diagnostic-ledger release barrier; the release drill rejects rollback across it before checkout, service stop, or marker creation. Migration 0038 is a world-turn release barrier with the same drill coverage; it rejects completed world turns without an object transition and result. Migration 0039 is a choice and game-rule template release barrier with the same drill coverage; it rejects choice transitions without every required value and ready templates without object content, and the replayed 0012 installs the same choice checks. Interrupted upgrades preserve old current as previous, initial adoption supports a missing candidate without inventing previous, and mismatched candidates fail closed. Local launchers stop the Compose stack without volume deletion before migration and restart; their ordering is self-tested. The desktop migration list embeds 0021, 0024, 0025, 0030, 0036, 0038, and 0039 (it excludes the Diagnostic migrations, including 0037) and applies them after stopping pg0/validating free ports but before spawning services; experimental desktop archives are forward-migration-only because an older binary cannot enforce a newer barrier. The 0030 preservation, cross-version budget/lease and legacy replay contracts pass locally; 0036 contracts prove source-journal replay, lossless legacy preservation, and owner-local deletion; 0030 exact-head CI, merge and deployment evidence is tracked in [issue #422](https://github.com/Wisdoverse/novelworld/issues/422), and 0036 acceptance is tracked in [issue #467](https://github.com/Wisdoverse/novelworld/issues/467). Migration 0007 replay derives lore chunks only for chapters without any chunk. It does not repair a stale or partial chunk set; `lore_migration_backfills_only_chapters_without_chunks` covers this boundary locally |
| §12.3 — marked qualification cold restore stops managed applications and syncs the exact marker before migration | Verified | H1, H5 | E8; without a current release or Diagnostic budget, the initial deployment stops the seven managed cold services in the selected Compose project and syncs the visible marker before PostgreSQL startup or migration. The offline release-state drill seeds a visible marker and running applications, injects stop and sync failures, and exercises successful retries. The migration double checks the selected project, stopped applications and exact marker bytes synced in that invocation. Retries promote the exact target with no previous release, clear the candidate and marker, and probe health and readiness. Diagnostic restore remains refused before the lock. The doubles establish script ordering and state transitions within the managed project |
| §12.4.1 — erasure records atomic with every user or canonical-novel deletion path, identifying payload limited to subject type and UUIDs with content-free bookkeeping fields, cascade-surviving | Verified | H1 | E9; `AFTER DELETE` row triggers on `users` and `novels` write inside the deleting transaction. Shared canonical novels no longer cascade from uploader deletion; drill B exercises account deletion and explicit canonical-novel deletion independently. The journal has no foreign keys, and its column set is asserted directly: subject type and UUIDs identify, while `erased_at`, `had_source` and `source_requeued_at` are named bookkeeping carrying nothing derived from content, profile or credentials |
| §12.4.2 — migration-path replay before services start, idempotent, removes matching subject rows, exactly-once source-key re-queue per database lineage with durable per-record bookkeeping (at most one repeat per restore) | Verified | H1 | E9; replay runs in the migration container the services wait on, and both the integration tests and drill B replay it twice with no further effect. The re-queue is gated on the record's own `had_source`, recorded by the delete that could still see the key, so a key is reconstructed for a subject row this database never held — proven with no other retained-source evidence present — and never enqueued speculatively for a novel that held none. Stamps restored from the artifact's own dump are retained, so those records repeat zero re-queues; a record from a foreign sidecar source enters unstamped and re-queues once. Deletions predating the migration are declared unknowable and are not backfilled |
| §12.4.3 — artifacts embed same-snapshot erasure exports with covered-through timestamps; restore stops writes, replays the union of sources, aborts on conflicting deletion facts with the retained-source marker merging monotonically, establishes live continuation only by equality of the create-once version-4 lineage token (manifest and dump tokens must agree with asymmetric absence aborting; wholly token-less artifacts restore through the disaster gate; restores regenerate the token atomically with reachability, recording the artifact token — or its recorded absence — as parent), refuses non-empty residual windows except through attest-or-erase (every account not covered by a collected record is retained with private state subject to independent erasures or erased; missing, duplicate and unknown account decisions refuse; collected canonical-novel erasures apply independently; the operator keeps services stopped if independent canonical erasure evidence is incomplete; covered restored accounts get automatic `replayed` attestation rows; all rows are durably recorded with subject, decision, both window bounds, the verified artifact digest inventory, operator identity, and timestamp), never contains an undecided account or serves one covered by any erasure record, rotates the JWT secret and deletes all persisted refresh tokens after verification and before services start, clears runtime configuration on final-account removal, and requires designating a retained administrator when decisions would leave none | Verified | H1 | E9; the sidecar export and the manifest's lineage token are both cut out of the single `pg_dump` stream, so manifest and dump agree by construction and the export cannot diverge from the dump; the covered-through timestamp is read immediately before that snapshot opens — never the archive-write time, and conservatively early, so a derived window is a superset. Drill C proves the token lifecycle end to end: migration replay preserves the token, two restores of one artifact produce distinct tokens each recording the artifact's as parent, a manifest disagreeing with its dump and an asymmetric absence are refused, a wholly token-less artifact restores only through the gate with an absent parent, and a failure injected before the atomic load/regenerate commit leaves no reachable data while one injected after it leaves the regenerated token — both retries face the gate. Continuation is token equality alone, so an unrelated or sibling database is gated. Collected-record accounts are excluded from the decisions the operator supplies, are rejected if named, and those in the restored data receive automatic `replayed` attestation rows with the full field set. Manifest and decision UUIDs, digests and timestamps are shape-checked whole-value, with timestamps additionally calendar-checked by the server that stores them, and the free-form operator identity is quote-doubled, an inverted window aborts, and the recorded inventory names only digests this run verified, labelled by what they cover. `restore_preflight_test.py` checks the account decision gate and captured SQL. Completing the account gate establishes no claim about canonical erasure source completeness. |
| §12.4.4 — scripted, encrypted, integrity-verified artifacts and fail-closed restore on corrupt or unverifiable input | Verified | H1 | E9; AES-256-CBC with PBKDF2 at 200 000 iterations, a SHA-256 manifest verified before any data change, artifacts written under temporary names and renamed only once all three outputs exist, and drill negatives for a corrupted artifact, a wrong key, and tampered manifest metadata. The ≤ 30 minute RTO scale rehearsal is not part of this evidence: [`scale_rehearsal.sh`](../infra/backup/scale_rehearsal.sh) is tooling only, never runs in CI, and its recorded run remains separate release evidence. Its fixture derives lore chunks with the product migrator before backup; that step is outside the restore clock and is not legacy-backfill RTO evidence |
| §12.4.5 — erasure records excluded from account export and free of source text, messages, profile data, and credentials | Verified | H1 | E9; the journal's column set is asserted directly, and both the production export port and the end-to-end export exclude erased subjects and the journal itself |
| §13.1 — FSD import boundaries | Verified | H4 | E7; [`check-fsd.mjs`](../frontend/scripts/check-fsd.mjs), required via `pnpm lint:fsd`, enforces downward imports, same-layer slice isolation and sliced-layer root public APIs across every source TypeScript module, including tests and mocks. Its negative self-tests cover these boundaries; only the documented same-slice and non-sliced composition exceptions apply. See the [canonical FSD contract](../AGENTS.md#architecture-constraints). No legacy allowlist; static enforcement does not prove semantic ownership or runtime behavior |
| §13.2 — shared catalog shows every ready novel, limits returned fields, and preserves existing shelves on repeated attach | Verified | H1, H4 | [`novel_pg_repo.rs`](../services/novel-service/src/infrastructure/persistence/novel_pg_repo.rs), [`repository_contracts.rs`](../tests/integration/tests/repository_contracts.rs), E7; the authenticated catalog keeps ready novels visible after attachment, excludes failed imports and import diagnostics, and the Novel serializer omits uploader identity and source locators. The shelf UI disables the repeated action; the repository leaves existing progress and deviation mode unchanged on a repeated request. This is structural evidence, not a live multi-reader journey. |
| §13.2–§13.3 — standalone import route/wizard and named progress component | Obsolete/corrected | H0 | Removed implementation prescriptions; the shelf and reader own those user outcomes directly |
| §13.3 — chat preserves reading context and branch choice blocks advancement | Verified | H4 | E7 |
| §13.4 — declared visual tokens and reading typography | Verified | H4 | E7; the browser-based gate (issue #167, required CI job `Frontend Browser A11y`) scans the critical journey (home, login, shelf, reader guided + open world, player entry, characters, settings, setup) in real Chromium with the full axe-core 4.13 WCAG 2.2 AA rule set — color-contrast computed from real styles, page-level rules (document-title, html-has-lang, meta-viewport) on the real index.html — plus a real-keyboard tab walk asserting reachability and visible focus indicators and a 320px reflow assertion; the current structural candidate passes 30 tests (9 page scans, 3 character-identity boundary tests, 3 gate-integrity tests, 8 keyboard tests, and 7 reflow tests) with zero reported axe violations. Real fixes it surfaced and landed: ChatPanel control aria-labels + 24px targets + empty-state contrast; NovelCard title as a keyboard-operable button; shelf meta/genre badge contrast; branch-choice and reader character-list purple (#6d28d9 -> #a78bfa); open-world start button and role badges (#0891b2 -> #0e7490); settings checkbox/API-key target size; a global `:focus-visible` outline. Determinism: Google Fonts are aborted by the suite so local and CI scan the same fallback-font rendering after `document.fonts.ready`; web-font contrast is recorded as a manual-review item. The jsdom axe scans (issue #165) were removed in favor of this single canonical suite. Still not WCAG qualification: manual keyboard/screen-reader/mobile review and the non-author golden journey remain open (H4), as do landmark structure on data-filled pages and web-font contrast |
| §13.5 — POST SSE framing, exact key reuse, commit acknowledgement, and bounded retries | Verified | H3, H4 | E3, E7 |
| §13.5 — server-owned identity/progress and retired `user_id` rejection | Verified | H2, H4 | E3, E7 |
| §14.1 — structured logs, trace context, and request outcome fields | Verified | H2, H5 | E8 plus the required production log-contract checker: all five services carry service + trace_id, and Gateway propagates a bounded X-Trace-Id; the checker validates JSON shape, end-to-end propagation, completion method, route template, status, elapsed_ms, and status/level mapping. Gateway unit coverage proves that error-only filtering retains service/trace context and omits raw URI values. The LLM client retry WARN tests cover a query-bearing failed endpoint and verify the exact public fields and record count across paired synthetic API, wrapped client, and wrapped JSON errors with different private data. Internal service calls, including the Gateway account-export fan-out, forward the request trace ID as `X-Trace-Id`. Evidence: shared-crate unit tests, one adapter test per internal client, a Gateway export test, and the checker's narrative-to-novel readiness hop. Work that starts outside a request, such as startup workers, has no trace ID. Cached Gateway readiness checks are shared across requests and send none. |
| §14.2 — liveness/readiness separation and Gateway aggregation | Verified | H2, H5 | E8 and Production Compose Smoke |
| §14.3 — private metrics route, bounded labels, key-scoped usage visibility, and no private content | Verified | H2, H5 | E8; embedding transport uses its own bounded `novelworld_embedding_*` namespace and cannot be misclassified as a chat operation in the closed `llm-observability-v1` budget contract. Billable chat series use only a one-way actual-key fingerprint, user-service filters the current platform/personal key server-side, and readers using the platform fallback cannot query its aggregate. The offline [quote snapshot and estimate tests](./LLM_PRICING.md) add native-currency token estimates/ranges and separate subscription quotes without changing metric labels or frozen budgets; historical account bills, remaining quotas, and representative deployment collection remain unqualified |
| §14.3 — suggested `character_id` metric label | Obsolete/corrected | H0 | Removed the high-cardinality, linkable label suggestion from the normative contract |
| §15 — internal-only services, Nginx-only host ingress, and Gateway-only application ingress | Verified | H2 | E8 |
| §15 — secret length, bcrypt, upload validation, and managed object keys | Verified | H2 | E2, E5, E8 |
| §15 — untrusted prompt boundaries and model output cannot authorize commits | Verified | H2, H3, H4 | E2, E3, E4 provide structural evidence; live adversarial qualification remains open |
| §15 — all SQL remains parameterized | Verified | H2 | Current-source review found bound persistence queries; H2 still owns automated/static and dependency gates |
| §15 — known-vulnerability dependency gate | Verified | H2 | E11; the AWS SDK uses its current `default-https-client` path, so the redundant legacy `rustls` feature no longer pulls vulnerable rustls-webpki 0.101.7 or h2 0.3.27; local cargo-audit 0.22.2 runs cover the root and independent desktop locks, and `.cargo/audit.toml` has no vulnerability ignores; jsonwebtoken uses its `aws_lc_rs` backend so the rsa crate is not in the tree; CI runs `cargo-audit` directly against both committed locks, and the frontend job runs `pnpm audit --prod --audit-level high` against the frozen lockfile, so a new Rust vulnerability or high/critical shipped-browser advisory fails the build. The desktop command denies new unsound advisories while carrying one exact, reachability-reviewed command-line exception for `RUSTSEC-2024-0429`: Tauri 2's Linux-only GTK3 graph pins `glib 0.18.5`, but neither the application nor the resolved graph calls `Variant::array_iter_str`, and GTK 0.18 cannot select the patched glib 0.20 until the upstream GTK4/WebKitGTK 6 migration lands. Dependabot now tracks the independent desktop manifest weekly, and desktop dependency PRs are excluded from automatic merge so the exception is re-reviewed on every Tauri/GTK/Wry graph change. Other acknowledged informational Rust warnings remain non-failing and are re-reviewed on chain updates; development-only frontend tooling is outside this production-dependency gate; deploy-time SBOM admission and platform-native signing remain open H2 items. Release-file provenance implementation and its exact source, run, and native acceptance evidence are owned by [Issue #274](https://github.com/Wisdoverse/novelworld/issues/274) |
| §15 — committed-secret scanning gate | Verified | H2 | E11; a local gitleaks 8.24.3 scan over the full commit history is clean under `.gitleaks.toml` — the committed default rule set uses regex-escaped upstream examples so historical false-positive fixtures remain allowlisted without committing complete credential-shaped literals, plus narrow allowlists for the CI `RUNTIME_CONFIG_KEY` smoke placeholder and two static provider model names (one history-only) — and the gate's detection strength is pinned by a self-test that plants a GitHub-shaped token, asserts the scan fails, and asserts the repository stays clean; CI now runs the digest-pinned `gitleaks:v8.30.1` image directly over the checkout with the committed `.gitleaks.toml` plus the runtime-token self-test |
| §15 — dependency license and source gate | Verified | H2 | E11; a local cargo-deny 0.20.2 `check licenses sources` passes with `deny.toml` — every dependency license satisfies the explicit permissive allow set, unlicensed is denied by default (the nine workspace crates now declare `license = "MIT"` matching the repo LICENSE), and unknown registry/git sources are denied; no exceptions are needed (dual MIT/Apache-2.0 crates and r-efi's MIT OR Apache-2.0 OR LGPL-2.1-or-later are satisfied without choosing the copyleft branch); CI adds the pinned `EmbarkStudios/cargo-deny-action@v2.1.1` step (required CI green, [PR #135](https://github.com/Wisdoverse/novelworld/pull/135)); advisories remain owned by cargo-audit |
| §15 — container image scanning gate | Verified | H2 | E11; local trivy 0.68.1 scans (HIGH/CRITICAL, vuln scanner) of all six application images report zero findings, the four Dockerfile base images are now digest-pinned, and the tag pipeline (docker.yml) scans every pushed image with digest-pinned trivy 0.74.0 and `--exit-code 1` so a finding fails the release (v0.1.0 pipeline green: [https://github.com/Wisdoverse/novelworld/actions/runs/32241695893], six images scanned clean); a native 2026-10-22 scan of the current pinned `pgvector/pgvector:pg18@sha256:2ba9ca5f…` reports 58 vulnerability rows (13 CRITICAL, 45 HIGH), comprising 32 Debian OS and 26 gosu Go rows, with no waiver; the candidate edge Nginx digest `nginx:alpine@sha256:060849a174666c53439dc7cecbf8f67e225c7cbfb1a44ca97915d9a172a81e6d` passed the native HIGH/CRITICAL gate with zero rows and its captured SBOM contains 73 components (72 reconciled packages) and zero vulnerability records; this is scan evidence only and does not establish compatibility, deployment use, or qualification |
| §15 — SBOM generation | Verified | H2 | E11; the current release pipeline generates one CycloneDX 1.7 SBOM per application image with the pinned trivy release and ships them with the release artifact, bound to the recorded image digest via `sboms/digests.txt`; `infra/security/generate-sboms.sh` is the local form. The earlier local and v0.1.0 release records report CycloneDX 1.6 and remain historical evidence, not the current producer contract; deploy-time SBOM admission remains open, while release-file provenance implementation and its exact source, run, and native acceptance evidence are owned by [Issue #274](https://github.com/Wisdoverse/novelworld/issues/274) |
| §15 — official release provenance through deployment for release.env, six SBOMs, digest sidecar, four desktop archives, and desktop checksums | Intended gap | H2 | E11 and [Issue #274](https://github.com/Wisdoverse/novelworld/issues/274); the release-file native signing/verification workflow is implemented and the issue owns its exact source, run, and native acceptance evidence. Automatic deployment-time provenance and SBOM admission remain unimplemented, so the full provenance-through-deployment chain remains an Intended gap even after release-file native evidence is accepted |
| §16 and former Appendix A — duplicate implementation, test, and prompt prescriptions | Obsolete/corrected | H0 | Removed stale copies; `AGENTS.md`, runtime validators/prompts, and Roadmap issues own those changing details |

## Implementation-defined selections

- Character extraction uses a representative first/middle/last sample and a
  bounded overlapping full-text chunk scan; successful chunk results are merged
  case-insensitively.
  The default character output mode remains `legacy-json`. The experimental
  `strict-json-v1` opt-in shares versioned domain response schemas with H1 V6
  and forces a response function on the official DeepSeek Beta endpoint.
  Unsupported configurations fail before dispatch; returned arguments still
  pass the existing local validators. Offline structure checks do not establish
  Beta compatibility, attribution accuracy, or H1 live acceptance. See
  [provider configuration](./LLM_PROVIDERS.md).
- Extraction is selective. The current prompts are
  `character-extraction-v12`, `canon-chunk-v13`, and
  `canon-event-grouping-v6`; stored Canon records
  `canon-chunk-v13+event-grouping-v6`. Character extraction asks the model to
  consolidate duplicate statements of one relationship and keep an
  independently meaningful change in authority, obligation, or relationship
  type; the merger removes only identical statements. Canon chunk
  extraction asks for attribution in every free-text field, separates a
  character's warning or prediction from a setting rule, and asks for one latest
  explicit state per selected character within the existing four-item ceiling.
  Event grouping asks the model to merge the
  components of one local milestone and keep independent decisions separate;
  the bounded merger applies the groups with no count cap or Rust semantic
  heuristic. It finds the shortest verbatim span in bytes that contains the
  member excerpts in order, without overlap. Alternative occurrences of the
  first excerpt can overlap. Equal byte lengths favor the earliest start.
  If the selected span exceeds 2,000 Unicode scalar values or no ordered span
  exists, the merger retains the individual events. Existing Canon is not
  re-extracted, and checkpoints are
  reused only under the exact prompt version that wrote them. Prompt tests prove
  instruction wiring and merger tests prove mechanics only; model compliance
  and live H1 acceptance remain unverified.
- Character chat visibility has three test boundaries. A recording model captures
  the final messages for full-book self chat, adopted-character chat, and
  source-backed excerpt chat. The PostgreSQL test checks that higher-ranked
  rows from another reader, book, or character cannot displace eligible results.
  Narrative tests check the explicit actors of each event and the latest four
  eligible summaries. The cases use synthetic data.
- Self-mode prompt context currently retrieves two independently bounded permanent
  candidate buckets: the ten most recently created UUIDv5 journey candidates
  and ten non-v5 legacy rows by importance/recency. Rust then authenticates the
  structured candidates and budgets at most ten permanent entries in total.
  It also retrieves up to five recent/important mid memories, up to five
  semantic results after direct permanent de-duplication, and the ten most
  recent committed messages. A Mid/Long row enters either prompt path only when
  its marker is non-null, no later than its own chapter, and no later than
  current progress. Consolidation rejects the whole batch if any actual source
  chat row lacks valid provenance and persists the maximum proven marker;
  legacy unmarked Mid/Long rows remain available to export and deletion only.
  Character mode instead retrieves only recent chat
  backed by persona-proven completed claims for the exact same persisted character
  identity; it omits memory layers and creates no derived memory projection
  because those rows lack durable reader-identity provenance. Pre-contract chat
  is retained for export and lifecycle deletion but excluded from online
  history, prompt, count, and replay. Self mode
  assigns each newly committed self turn a durable sequence and registers one
  exact twenty-message summary window per ten new turns, with a fixed Mid result
  identity and exact source, scope, provenance, and claim/lease fences. A bounded worker
  recovers only known-unsent work; dispatched errors/expiry retain terminal
  unknown state without another logical model call. Mid insertion and saved
  state share one fenced transaction. Historical and rollback-period chat are
  not backfilled, and rollback to an older Agent suspends this guarantee.
  See [ADR 0005](./adr/0005-durable-chat-summary-windows.md) for adoption,
  eligibility, deadlines and evidence limits. It attempts best-effort mid-to-long
  promotion after that one Mid commit, and gives every committed open-world turn
  a durable memory-projection state. `pending` is compensated by exact-key
  replay or a bounded durably rotating Narrative scan; a different key cannot
  acquire the same user+novel authority slot, and `saved`/`skipped` are
  terminal. Both paths reuse the existing deterministic Agent write and
  terminal CAS. Projection eligibility is followed by source-high-water and
  self-identity rechecks before terminal acknowledgement, so a concurrent
  rewind or identity change returns a content-free conflict and preserves
  `pending` until a later safe scan or exact replay. Authenticated facts receive
  whole-entry budget
  before legacy prose and are then shown in causal order. A late-compensated
  early turn can still fall outside the ten-row journey-candidate window, so
  this is not a continuous long-trajectory guarantee.
- Permanent embedding policy (H0 contract decision, H3 evidence): embedding is
  an optional search projection over an authoritative directly retrievable
  fact. Compatibility relies on the already-nullable memory embedding column
  and existing direct reader; retention/deletion is unchanged. New journey
  facts use a fixed private UUID v5 namespace over the client UUID v4 turn key
  and contain only structured action/validated mutations. The prompt consumer
  also verifies that UUID against the embedded turn ID plus local
  layer/importance/character/user/novel/witness/chapter metadata, validates
  counts and character-specific action/event/relationship shapes, and requires
  the input to equal the known-field provider-safe representation. That shared
  gate runs before insertion/`saved: true` and during retrieval; unknown or
  otherwise non-equivalent protocol content is rejected and omitted rather
  than partially accepted. JSON content alone cannot claim authority. Migration
  0020 adds `world_turns` projection status, acknowledgement time, and the
  unresolved-turn uniqueness contract. Its first adoption terminal-skips
  pre-contract completed turns instead of fabricating witness facts and retains
  their memory rows for export and lifecycle deletion. Agent direct and semantic
  prompt consumers quarantine the former permanent/importance-7/UUID-v4
  producer class; later replay never skips a new pending turn. A PostgreSQL 18
  test proves first adoption, replay safety, and lossless row preservation.
  E1/E3/E4 deterministic tests cover fact-first insertion,
  concurrency, restart, scope, zero-call independence from embedding
  availability/latency, terminal replay, and
  explicit-witness skipping. Agent replay tests independently vary the stored
  layer, character, reader, novel, chapter, importance, and canonical content.
  They verify that equivalent JSON replays despite changes to stored creation
  time and embeddings. The in-memory repository proves conflict handling.
  The PostgreSQL contract separately checks competing inserts for one ID.
  Rollback must preserve existing nullable-
  embedding facts and cannot promote legacy prose into authoritative facts.
- The current character-visibility selection is explicit-ID-only: an action is
  visible only when its kind is `converse`, `ally`, or `oppose` and its target
  is the character UUID. Only that observable kind+target pair crosses the
  boundary; the reader's free-form `intent` is omitted as private motivation.
  Player-origin events use their own actor IDs; numeric
  relationship score does not expose the originating action or private intent.
  Relationship-change prose, perception, and model-generated reasons are
  omitted because they have no independent per-character witness provenance.
  Narrative and Agent both enforce the action kind+target rule, and Agent also
  checks event actor membership. The provider-facing JSON is a separate
  allowlist: it excludes player/routing UUIDs, protocol/model fields, player
  name/location, choices, and active threads; only the relationship score,
  character goals and canonical event,
  directly targeted actions, and actor-listed events remain. This model does not
  infer co-location, line of sight, hearsay, or later knowledge propagation.
  The producer scans at most 100 committed turns and returns the latest four
  matching actions in causal order; older visibility remains outside this
  structural slice. Branch choices are omitted because they do not carry
  per-character witness provenance. The producer attaches the committed
  session's unlocked-through chapter as a
  canonical source high-water; Agent omits the entire derived world view when that mark is
  absent or beyond latest persisted reading progress.
- A `PlayerEntity` checkpoint is the upper branch-choice boundary. Existing
  branch choices or chapter-tagged player events beyond a proposed checkpoint
  reject player creation; a new choice beyond the stored checkpoint rejects,
  and all new branch choices reject after open-world entry. Exact same-index
  replay is evaluated before those new-choice guards but not before the durable
  choice/projection consistency fence. Player creation, open-world entry,
  choice commit/replay, and world-turn reservation/completion require a
  one-for-one exact match between durable node-backed choices and the JSONB
  projection; missing, duplicate, unkeyed, malformed, or mismatched legacy
  entries return a typed conflict with no new authoritative write. Every new
  world action also revalidates the full committed prefix against the sealed
  entry checkpoint; inconsistent legacy state conflicts before provider
  invocation or world commit rather than projecting a fact at a lower chapter.
- Original-player entry accepts `location_id: null` when no Canon place is
  visible at the chosen checkpoint or the reader leaves it unspecified. A
  supplied place is still checked against that checkpoint, so future-only
  names remain hidden and forged IDs fail before persistence. Local Narrative
  tests cover empty-list creation, exact retry, world entry and forged-ID
  rejection; Agent's private context decoder accepts the absent location, and
  frontend component tests cover empty-list submission and display.
- Browser principal transitions fence delayed protected responses by the
  initiating bearer and, when known, user id. Tests hold an A-session `401`,
  identity refresh, account deletion, and account export across a B login: B's
  token, query/chat cache, and pending action survive, and A's export never
  reaches Blob/download APIs. An `auth_token` storage event clears query/chat
  state and requests reload/re-authentication; unchanged-token and
  refresh-token-only events are ignored.
- The exact schema-transition marker controls marked restore outside
  Diagnostic mode. Diagnostic restore refuses before it takes the release
  lock. Existing-release restore checks the marker against the current
  release's schema barriers and syncs it before migration. Marked qualification
  cold restore stops the seven managed cold applications and syncs the found
  marker before PostgreSQL startup or migration. Initial recovery checks all
  required barriers, accepts an absent candidate and rejects an unexpected
  previous release. Both marked restore paths reject a mismatched candidate.
  Each deployment path requires successful, empty Git status checks before and
  after checkout. The drill injects status failures with empty output and
  checks that the first guard prevents checkout and the second prevents
  deployment.
- Promotion follows successful migration and service health. The target
  tempfile and any former current renamed as previous are synced before
  current replacement. Finalization syncs the promoted pair and staged
  candidate removal before unlinking the marker. If that sync fails, the
  marker stays in place. A failed sync after unlink reports failure with the
  promoted pair already synced and the marker absent from the live namespace.
  The drill injects both failures and replays after the last failure using the
  promoted pair, both with and without the exact pre-unlink marker. Normal
  restore and healthy rollback first discard any unmarked candidate and use
  the same transition finalization. Legacy rollback-marker recovery remains
  for compatibility. The tests exercise script order and filesystem state
  through dependency doubles. Live image health and persistence after physical
  power loss have separate evidence.
- Migration and Narrative readiness accept the unresolved-turn authority index
  only with exact relation/definition plus `indisunique`, `indisvalid`,
  `indisready`, and `indislive`. A failed concurrent unique build leaves an
  exact-name invalid index; the integration drill proves readiness rejects it,
  replay replaces it, all flags become true, and duplicate unresolved authority
  is rejected again.
- After an open-world source high-water exists, server reads and final
  generated responses recheck current progress. Behind that boundary, player
  entry/world state/session/turn/choice/node responses are content-free typed
  conflicts. Effective chapter reads are the exception: they return immutable
  canon with `generated=false`, recheck after in-flight generation, and reveal
  the durable player projection again only after rereading. The browser applies
  the same rule synchronously to cached prose and refetches after progress
  changes.
- World-action recovery persists one bounded, schema-validated `(action,
  Idempotency-Key)` pair per user and novel in browser `sessionStorage`. It is
  retained while a matching journal row remains projection-`pending`; a
  terminal POST reports `saved`/`skipped` directly, with journal confirmation
  retained for older response shapes. Clearing a committed action also requires
  a refreshed active world view for the original user and novel at or beyond
  the committed turn. An explicit terminal rejection can clear an uncommitted
  action. Authentication principal
  confirmation keeps the confirmed principal's recovery keys and removes other
  principals', while synchronously clearing private query/chat cache before the
  new principal is exposed. Delayed old-principal mutation results cannot write
  their private response into cache; they only invalidate/refetch active
  current-principal truth. Logout, successful account deletion, missing
  credentials, or a confirmed `401`/`403` clears private cache and all recovery
  keys. Transient authentication/deletion failure retains both. Successful
  shelf removal clears only the exact current
  user+novel key; failed removal retains it, and unrelated storage is preserved.
  This survives a reload/remount in that tab session. If storage is blocked,
  the stable server view returns only the same-session, semantically valid
  `in_progress` action/key for explicit replay. This is not cross-device
  persistence or a server background-reconciliation mechanism, and an expired
  lease may still be superseded under the existing concurrency contract.
- Source bytes are retained only when S3 is enabled. With retention, file
  imports accept at the `source` stage and rebuild deterministic chapters from
  the retained object (format resolved from validated-bytes magic). Without
  retention, chapter splitting is request-local and an interrupted import
  requires re-upload.

- Same-world source admission retains immutable origin and optional schema-v2
  active context, pinned-model complete evidence, one-chapter fencing and an
  owner-local exact-key journal. Monotonic Novel progress and reader recovery
  synchronize routing without stale automatic rewinds. The reader automatically
  admits one next chapter after a terminal current turn exhausts the scene's
  scheduled/delayed events. Turn/source equality prevents repeat admission after
  reload; fresh same-user identity/Player/progress and all recovery fences remain
  required. Empty scenes advance on subsequent turns, and the book end stops
  admission. Browser and hook tests cover this control without a scene click.
  Fresh progress reads plus Novel's atomic exact-chapter/self guard reject
  another tab's rewind or identity change before any automatic progress write;
  owner PostgreSQL tests cover the read-to-write race.
  The receipt endpoint and reader recovery in [#694](https://github.com/Wisdoverse/novelworld/issues/694)
  confirm a committed admission by its original key after response loss.
  Automatic confirmation uses scoped reads and preserves deliberate rewinds.
  [Issue #753](https://github.com/Wisdoverse/novelworld/issues/753) adds 20
  deterministic handoffs across receipt, world, saved progress, and query
  cancellation waits. The real hook and QueryClient are exercised with
  deferred reads that can complete after abort. The tests cover route, reader
  identity, principal, novel, and operation replacement on remount. They
  alternate which confirmation completes first across overlapping schedules.
  Three controls cover active-scope success, saved progress rewind, and a
  retried receipt read.
  An independent owner and operation model checks cache, navigation, and
  pending keys after each resolution, with zero source or progress writes.
  Removing the check after query cancellation makes the property fail.
  This evidence covers frontend ordering with mocked responses.
  World/turn/source writes
  share world-row-first locking; historical memory source coordinates remain
  attached to committed snapshots. Migration 0036 is a release barrier.
  [Issue #467](https://github.com/Wisdoverse/novelworld/issues/467) owns source admission;
  [Issue #478](https://github.com/Wisdoverse/novelworld/issues/478) owns automatic
  implementation and acceptance evidence; [ADR 0013](./adr/0013-same-world-source-progression.md)
  defines the changed contract. Local/CI proof and deployment do not substitute
  for live provider quality, recovery qualification or user semantic acceptance.

## Change and approval process

1. A normative change names its affected product claim, owner horizon,
   compatibility and lifecycle impact, evidence gate, and rollback.
2. The change updates `SPEC.md`, this ledger, and the checksum together.
3. Thresholds and supported slices are approved before the implementation they
   judge; the judged change cannot weaken its own gate.
4. Merge plus required CI establishes **Landed** evidence only. Live quality,
   recovery, security, accessibility, deployment, and observation retain their
   Roadmap gates.

The approved [`qualification policy`](./QUALIFICATION_POLICY.md) owns the
journey/evaluation slices and threshold process.

## Recorded H0 reviews

| Perspective | Reviewer | Disposition | Evidence and unresolved risks |
|---|---|---|---|
| Current-truth | Fresh-context review agent, non-author | Pass with limitation | Verified the remaining-gate list, scope ownership across all H0 bullets, and that this approval is the correct minimal next outcome; fixed the envelope status-label drift. Agent-supplied, not human sign-off |
| Contract/design | Fresh-context review agent, non-author | Pass with limitation | Audited slice coverage, anti-gaming, guardrail, and evidence-class rules of the qualification policy; landed fixes — the deterministic test provider and recorded fixtures can never satisfy Baseline/Qualification provider identity, and explicit guardrails now cover non-authoritative projections served as authority and unusable failure states. Agent-supplied, not human sign-off |
| Adversarial overclaim | Fresh-context review agent | Pass with limitation | Evidence recorded in [#123](https://github.com/schorsch888/novelworld/issues/123) and fixed in [#124](https://github.com/schorsch888/novelworld/pull/124). Agent-supplied, not human sign-off |

The automated H0 `make verify` record, exact SHA, and successful run URL are
tracked in [Issue #270](https://github.com/Wisdoverse/novelworld/issues/270).
Required CI on the final commit and the independent maintainer, product,
security, accessibility, and legal reviews named in
[`PRODUCT_CONTRACT.md`](./PRODUCT_CONTRACT.md) remain required. These gates
match the ROADMAP H0 exit evidence list and [`review protocol`](./ROADMAP.md);
the agent records above are evidence with a recorded limitation, not human
sign-off.

## Recorded H2 reviews

| Perspective | Reviewer | Disposition | Evidence and unresolved risks |
|---|---|---|---|
| Adversarial threat model | Fresh-context review agent, non-author | NO-CRITICAL-HIGH | Falsified THREAT_MODEL claims against the current code (HS256/aws_lc_rs JWT, auth matrix, identity headers never read downstream, constant-time internal tokens, settings key non-disclosure, provider SSRF allowlist, S3 key construction, nginx posture). Two Low findings fixed: the three `/internal` canon/player/world-entry routes now enforce the internal service token (the narrative client sends it), and THREAT_MODEL now states refresh tokens are stored plaintext (accepted for the self-hosted profile, recorded in SECURITY.md). Agent-supplied, not human sign-off |
| Integration contract | Local run, agent-executed | Pass | All eight integration binaries (45 tests: repository contracts, auth flows, redis cache, account export, backup/restore, legacy migration replay) pass against `docker-compose.test.yml` after the session's changes (aws_lc_rs JWT backend, internal-token wiring, RFC 5321 validation, envelope normalization). The host lacked `psql`, so the migration-contract test used a scratch container shim — CI's integration job passes on ubuntu-latest with `psql` preinstalled ([PR #135](https://github.com/Wisdoverse/novelworld/pull/135)) |
