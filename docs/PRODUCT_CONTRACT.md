# NovelWorld Product Contract

Status: **Current envelope `private-preview-v1`** (declared by the merged
reviewed change). It does not make H0 complete or qualify a public release.

This document answers one question: what can NovelWorld honestly promise now?
[`README.md`](../README.md) describes the product, [`SPEC.md`](../SPEC.md)
defines intended normative behavior, and runtime code, migrations, and tests
remain the evidence for current behavior. The
[`Roadmap`](./ROADMAP.md) owns gaps and qualification.

## Evidence terms

- **Accepted** means the current runtime validates and processes the input. It
  is not a quality or reliability claim.
- **Structurally verified** means deterministic tests exercise the contract. It
  is not live-model evidence.
- **Release-qualified** means the version-matched live, adversarial, recovery,
  security, quality, and cost gates required by the Roadmap have passed.
- **Unsupported** means no compatibility, safety, quality, or operations promise
  is made, even if part of the runtime happens to work.

No language, format, provider, model, browser, operating system, deployment, or
accessibility slice is currently release-qualified.

## Current envelope

| Dimension | Current contract | Evidence boundary |
|---|---|---|
| Deployment | Operator-controlled, private, single-node Docker Compose preview on localhost, or behind an operator-managed encrypted private-network/TLS boundary | Production Compose and CI exercise one instance of each service. Internet exposure is unsupported; default Nginx has no TLS termination (the headers below are not a substitute for it); it serves baseline security headers (nosniff, clickjacking denial, same-origin referrer policy); gateway CORS is restricted to the documented preview origins (`CORS_ORIGINS`), and downstream routers stay permissive but are not browser-reachable in this envelope. The supported schema-transition sequence stops old Narrative before exposing candidate client assets, verifies world actions are retryably fail-stopped, then stops old Novel and Agent processes before migration. The required barriers are 0021, 0024, 0025, 0030, 0036, 0037, 0038, and 0039. Migration 0030 additionally requires both old Novel and Narrative writers stopped and drained because the old Novel writer is incompatible; compatible versions start together. Existing v1 profiles/sessions remain on v1; zero-downtime world actions are not claimed. A durable exact-manifest marker is synced immediately before migration; every marked transition rolls that exact target forward, the target tempfile and any former current renamed as previous are synced before current replacement, promoted state is synced before marker removal, and removal is synced again. Adoption requires all eight barriers, while upgrade, marked restore, and rollback reject a backwards crossing. The one-time Redis 7-to-8 re-pin is supported only as a documented cold re-adoption of a no-user Unix preview: ingress and writers stop, the non-authoritative Redis projection and deletion-tombstone volume is deliberately discarded, PostgreSQL is retained, and the archived Redis 7 manifest ceases to be recovery authority before Redis 8 starts. CI proves fresh-volume Redis 8 compatibility and exact image identity, not that manual cutover sequence, host-crash recovery, a Windows in-place transition, or preservation of Redis projections. The drill pins application-schema ordering and simulated process recovery; real Linux host power loss and live registry/image health remain unqualified. An installation whose active release tooling predates these controls needs a control-only release before the migration release. |
| Platforms | Linux shell and Windows 10/11 launchers with Docker Compose | Windows `start.ps1` stops the old project without removing named volumes before `up --build`, rerunning the one-shot migration with old writers quiesced; its down-before-up order is pinned by `start.ps1 -Check`. Unix `start.sh`, also called by Jenkins, builds images before stopping the project, so a build failure leaves the old stack running; after success it stops old writers before migration and starts with `--no-build`. Both paths preserve named volumes, and zero-downtime world actions are not claimed. Desktop startup stops pg0, refuses occupied service ports, embeds migrations through 0039 except the Diagnostic migrations 0026, 0028, 0029, and 0037, and applies them before spawning services. The existing 0030 writer shutdown barrier is unchanged; 0031, 0033, 0034, and 0035 are additive. Series journeys require matching Novel, Narrative, and frontend versions; older peers reject the series prompt. After series-bound state exists, returning to an application that cannot read it is unsupported. Experimental desktop archives support forward migration only. Linux paths run in CI; portable Windows/Linux/macOS GitHub Release assets remain experimental until their version-matched artifacts pass the required journey and signing gates. This is not a qualified OS/browser matrix. |
| Input | Direct UTF-8 text paste up to 5 MiB; UTF-8, BOM-marked UTF-16, or GBK TXT up to 10 MiB; EPUB or text-extractable PDF up to 20 MiB; extracted text up to 20 MiB | Parsers and limits are tested. Scanned/image-only PDFs, DRM, malformed archives, and successful semantic extraction are not promised. |
| Language | Simplified Chinese and English have deterministic chapter-splitting and lore-retrieval fixtures; authenticated readers can request a provider-backed, on-demand Simplified Chinese rendering of the visible chapter body without changing the stored source; predominantly Chinese chapter text remains in source mode and bypasses translation claims and provider calls, using a bounded script-ratio heuristic. The reader and Novel Service count characters with the Unicode Alphabetic property in the ratio denominator. Completed translations are durably shared by exact source hash across readers of the same canonical chapter, and a PostgreSQL lease prevents concurrent cold requests from duplicating provider work; generated narrative transitions require Chinese text (English is rejected fail-closed by the validator); the UI defaults to English and provides complete English and Simplified Chinese catalogs through a persistent, accessible language selector; UI controls, local errors, document language, and date/number/currency formatting follow the selected locale independently of source text or generation language; invalid or unavailable browser storage safely falls back to English | Translation request bounds, source-bound reuse, concurrent claim fencing, source/translation switching, and failure fallback are structurally tested; a provider success followed by a database write failure can still require a later provider retry because the two systems cannot commit atomically. Translation quality is provider-dependent and has not passed a representative live-provider gate. “Any language” is unsupported. |
| Models | Operator-managed platform configuration through protected Settings after administrator bootstrap or environment variables, with optional per-user encrypted provider configuration for signed-in readers | First run does not require or test a provider. Adapter compatibility, encrypted-at-rest storage, and recorded fixtures do not qualify a provider/model/version combination. Provider behavior, prices, retention, and safety can change independently. |
| Key usage and cost visibility | Current-key Prometheus token increments with offline official-price snapshots, native CNY/USD subtotals, and separately identified subscription quotes | [Pricing limits](./LLM_PRICING.md) apply: missing request time/context/mode yields a current-price range; unverified or retired prices remain unpriced. Missing cache metadata and fees outside the token categories prevent historical bill reconstruction. Subscription quotes neither establish backend-use eligibility nor infer the bought tier, paid bill, or remaining quota. |
| Architecture | Static Cloud Native, DDD, and microservice source boundaries for the private `single-node-v1` topology | The versioned Rust architecture gate checks five runtime packages, reviewed local helpers and transport capabilities, layer/package edges, HTTP adapter placement, analyzable SQL and routine ownership, canonical relation/routine/view/trigger inventory, declared FK/trigger debt, and static process hooks. It does not prove database grants or isolation: one role/schema remains shared, with 21 cross-owner cascading FKs, two lifecycle-trigger accesses, five cross-owner trigger/routine bindings, eleven exact historical migration audit hashes, and narrow readiness dependencies. It also does not exhaust unknown external crates or generated code, or qualify drain/timeout completeness, recovery, monitoring/alerting, replicas, horizontal scaling, or public-cloud operation. |
| Scale | `single-node-v1` is a deterministic capacity policy | It is a small CI profile, not an Internet-scale or sustained-load claim. |
| Accessibility | Basic semantic status/error controls exist in the React UI | No browser, keyboard-only, screen-reader, contrast, zoom, or user-journey matrix has been qualified. |

### L0 installation bootstrap and deferred configuration

The supported interactive server launcher requires the bundled PostgreSQL
identity at L0: it guides the role and database names, generates the database
password, writes `BOOTSTRAP_L0_COMPLETE=true` only after validation, and
automatically restarts before Docker or any business service starts. Valid
preseeded or older environments migrate without prompting; an unconfigured
non-interactive launch fails closed. PostgreSQL remains a hard readiness
dependency. The L1 JWT, runtime-encryption, and internal-service roots are
generated after restart.

The base Compose profile then persists `CACHE_MODE=postgres`, reaches readiness
without Redis or an LLM key, and elects the unique first administrator without
a provider call. The administrator configures the platform model later through
protected Settings. AI-backed operations remain unavailable with typed
`503 llm_not_configured` failures until then. Redis, per-user model keys,
monitoring, embeddings, image generation, and initially disabled S3 remain
deferred or explicit capabilities under their own contracts.

NovelWorld is not a minor-directed service. The operator is solely responsible
for restricting or authorizing access. NovelWorld does not currently provide
age assurance, rights clearance, content moderation, complaint, or takedown
operations.

### Same-world source admission

The reader automatically enters the next source scene after a terminal committed
turn when the current scene has no scheduled or delayed canonical events. Each
user's turn clock and event state are independent; the shared source graph stays
immutable. Each completed turn can admit at most one chapter, so an empty extract
can advance with the next turn without a reload jumping through the whole book.
Normal progression requires no separate next-scene click.
Automatic admission and exact-key source recovery use a fresh progress snapshot
and an atomic self-identity/chapter guard. Another tab's rewind or identity
switch cannot be overwritten between that read and the progress write.
Novel advances reading progress monotonically and reads the exact pinned Canon;
Narrative admits fully evidenced new definitions and events under the same
world authority. Prior definitions keep their original content, even when a
later extract repeats an identity with changed text or future citations.
Narrative rejects duplicate identities within one definition type, including
duplicates of prior identities. New definitions need complete source citations
within the target chapter limit. A validation failure leaves the world
unchanged. The original entry, rules, character and committed history remain
intact. Admission itself performs no generation or dice roll. Subsequent
ordinary actions consume the effective source context; the extract may contain
no newly eligible event, and failed dice checks retain their usual meaning.
If the admission response is lost, the reader automatically checks the original
operation key. A committed receipt lets the reader reopen the current authorized
chapter without another admission or progress write. If refreshing the world
fails after confirmation, retrying the refresh only reads the current state.
If the service cannot confirm the key, the reader retains it for explicit
recovery. Reading rewinds hide later derived content. Matching Novel, Narrative and frontend versions are
required before exposing this operation; 0036 prevents unsupported rollback.
[ADR 0013](./adr/0013-same-world-source-progression.md) defines compatibility and
[evidence issue #467](https://github.com/Wisdoverse/novelworld/issues/467) tracks
source, database, browser, CI and local deployment evidence separately. This
capability does not qualify generated plot quality or historical Diagnostics.

## Responsibility boundary

Protected Settings includes domestic model APIs and distinct CN/international
Coding/Token Plan presets where official endpoints exist. Model suggestions are
editable account IDs, and switching provider, region or plan requires a newly
entered Key. This is configuration/transport compatibility, not live-model
qualification or permission to use a coding subscription in an application backend;
see [provider configuration and limits](./LLM_PROVIDERS.md).

The operator must:

- admit only trusted users, keep the service off the public Internet, and add
  transport encryption before any non-localhost access;
- have the rights or permission needed to process each uploaded work and its
  generated derivative content;
- disclose the configured model/image providers and obtain any required user
  consent before sending source excerpts, prompts, conversations, or image
  descriptions to them;
- configure provider retention, regional processing, content safety, spending
  limits, credentials, TLS/firewall controls, monitoring, backups, and deletion
  for data outside NovelWorld;
- treat generated text and images as untrusted output and review their use.

NovelWorld owns the application-layer identity, authorization, commit,
idempotency, export, and deletion contracts documented in the
[`SPEC`](../SPEC.md), [`threat model`](./THREAT_MODEL.md), and
[`retention contract`](./DATA_RETENTION.md). It cannot erase provider logs,
provider-hosted image bytes, operator logs, or backups.

## Product claim ledger

| Product claim | State now | Evidence or gap | Owner |
|---|---|---|---|
| L0 installation and first-run administrator/model setup | Structurally verified | Required PostgreSQL identity is validated and committed before one launcher restart; the first administrator is a single durable winner without a provider call; later settings keys are encrypted before PostgreSQL storage and environment configuration takes precedence | H2 |
| One-click and bounded batch import | Accepted and structurally verified inside the input limits | A request accepts one novel, or up to five uploaded files whose source bytes total at most 40 MiB. Batch acceptance commits every independent Novel, shelf/progress row, chapters or retained-source boundary, and pending durable job in one PostgreSQL transaction; it attempts to claim one job only if parsing capacity is available and leaves pending work to the existing leased recovery path. Parsing admission does not block upload acceptance. The browser selects up to 50 files and sends bounded requests sequentially; the full selection is not atomic, and unknown batch outcomes require shelf inspection before resubmission. Import POST responses report `accepted`; status/list reads own parsing progress. No batch aggregate, pause, cancel, or per-file metadata editor is claimed. Single-import fenced leases resume `source`/`chapters`/`enriched` work; live kill drills at the `chapters` and `enriched` boundaries pass in CI, and the S3 `source`-boundary drill passes in required CI ([PR #135](https://github.com/Wisdoverse/novelworld/pull/135)); cross-attempt provider calls stay inside `import-provider-budget-v1` (3-claim ceiling, terminal `budget_exhausted`); live semantic quality remains unqualified | H1 |
| Shared parsed novels with private user worlds | Structurally verified | The authenticated shared catalog lists every ready canonical novel, including books already on the reader's shelf; pending, parsing, and failed imports stay out. Catalog responses exclude uploader identity, source storage locators, import diagnostics, and reader-private state. Already attached books are labeled and cannot be added again. A different reader can attach the same canonical novel without uploading or parsing it again; shelf authorization, reading progress, identity, deviation mode, choices, chat/memory, and world state remain user-scoped. Repeating an attachment preserves existing progress and deviation mode. Deleting the uploader preserves the canonical asset for other shelves. Automatic same-content detection is not claimed; reuse is an explicit catalog action. | H1, H4 |
| Canonical world model and relationship graph | Structurally verified | The legacy relationship graph remains empty until the owned novel is `Ready` at exact full progress, with a final progress recheck and its existing shape. The additive `source-v1` view uses immutable Canon v1 chapter citations. It publishes a whole first extracted fact only when all citations match unlocked owned chapters and both endpoint names have lexical first-appearance proof. It rechecks ownership, Ready status, total chapters, and unchanged progress after source I/O. Every success and error is `private, no-store`. No provider call or schema change is needed. At the same exact-full boundary, Agent consumes a bounded requested-character projection of source-validated Canon v1 goals and relationships through authenticated Novel HTTP, with final progress recheck, strict scope validation, untrusted JSON quoting, and committed per-reader state precedence. Domain, handler, real PostgreSQL/HTTP, and browser tests cover the source read boundary. The source view does not describe relationship evolution or private player state. Representative live quality remains unqualified | H1, H3 |
| Character personality and authentic voice | Intended gap | Self readers can talk to an introduced character before finishing a Ready novel. The early prompt uses a literal passage from the first-appearance chapter and visible recent chat. Whole-book persona, Canon grounding and the world summary require exact full progress. [ADR 0015](./adr/0015-chapter-evidence-chat.md) defines source selection and recovery. The [DeepSeek live baseline](./evidence/deepseek-v4-flash-live-baseline.json) predates both prompt contracts. Representative character voice remains unqualified. | H3 |
| Generated portrait for every character | Obsolete claim | Avatar generation is a non-authoritative projection, capped at 30 characters per import and six concurrent provider requests service-wide, and stores provider-returned URL metadata | H0 decision recorded here; any quality slice belongs to H3 |
| Four-layer memory continuity | Intended gap | New-protocol world turns durably remain `pending` until an explicitly witnessed protagonist fact is `saved`, or eligibility is terminal `skipped`; a different key cannot advance the same user+novel while that authority slot is unresolved. Exact-key replay and Narrative's bounded durably rotating recovery scan both compensate without another world commit, using the same identity, source-visibility, deterministic UUIDv5, Agent HTTP, and terminal-CAS path. Agent authenticates the full scope/shape, fixed importance, and known-field schema before fact-first insertion or retrieval; journey ingress intentionally makes zero embedding calls so optional search work cannot delay authority. Direct retrieval is chapter-bounded, reserves whole-entry budget for authenticated journey facts, and excludes generated prose and unrelated mutations. Both direct and semantic paths expose these journey facts only to a persisted `self` identity snapshot. New self-chat summaries use durable prospective ten-turn windows: known-unsent work can recover, while a dispatched failure/unknown outcome is terminal without another logical model call; exact source and fenced Mid publication survive later chat and restart. Historical/rollback-period chat is not automatically backfilled, and older-Agent rollback suspends this guarantee ([ADR 0005](./adr/0005-durable-chat-summary-windows.md)). New Mid/Long rows carry the maximum persona marker of every actually summarized, proven chat row; a missing, invalid, or future marker blocks consolidation and prompt use. Legacy unmarked Mid/Long rows remain exportable and deletable but are excluded from direct and semantic online paths. Character mode still fails closed because memory rows lack durable reader-identity provenance: it omits mid/long/permanent/semantic candidates and projection, retaining only progress-bounded recent chat backed by completed, persona-proven claims for the exact same character. First adoption terminal-skips pre-contract completed turns because their witness provenance cannot be proved, retains old rows, and quarantines the former permanent/importance-7/UUID-v4 producer class from direct and semantic prompts; this may hide a legitimate legacy row in that narrow class. Permanent semantic enrichment, historical fact backfill, continuous late-compensation-window guarantees, and qualified live provider/lifecycle quality remain open, so H3 is not complete | H3 |
| Branching and open-world action | Structurally verified for one player timeline | Exact committed-choice replay remains valid while a different index conflicts. A new choice commits only against the locked fingerprint used for generation and at a strictly later choice chapter; stale drafts roll back without partial rows. A choice rewrite atomically replaces an older same-chapter continuation, including legacy exact replay rebuilt from its committed consequence. `PlayerEntity` creation rejects a checkpoint behind committed branch history; its initial location may be `null`, while a supplied place must be visible at that checkpoint so empty extraction does not block entry or reveal future locations; competing definitions/checkpoints elect one winner, its checkpoint bounds later choices, and open-world entry rejects every new branch choice with typed conflict semantics. Before open-world entry, self-mode character chat may receive only the latest four committed transition-event summaries that explicitly list that character; Narrative filters them by its final progress read, retains only the requested user/novel/character scope plus requested-actor provenance, and omits choice text, consequence prose, locations, relationships, threads, and non-scope node/choice/world-turn identifiers. Agent independently validates scope, order, actor provenance, size, and source high-water, then projects only chapter plus summary, so no UUID reaches the provider prompt; it omits the whole branch context after a rewind. The first committed open-world start seals its entry context; later valid starts resume that winner and cannot rewrite it from a fresh candidate. Every new action revalidates the complete committed prefix against that checkpoint, so inconsistent legacy state conflicts before provider/world commit and cannot lower fact provenance. After entry, character chat omits choices, location, unscoped threads, player/routing IDs, and technical metadata, and sends only a provider allowlist with the numeric relationship score, character goals and canonical event, the latest four directly targeted `converse`/`ally`/`oppose` actions from a bounded 100-turn scan, and actor-listed player events. Relationship-change prose, perception, and model-generated reasons have no independent witness provenance and are omitted; actions/events are checked at both producer and consumer boundaries. Derived world context carries a canonical source high-water. After a rewind below it, player/world reads, new actions, replays, and final choice/node responses return content-free `reading_progress_behind_world`; an effective-chapter read returns immutable canon with `generated=false`, including after an in-flight generation race. The browser synchronously replaces cached player/world content with canon and refetches after progress changes. Version 2 preserves the old world-only internal response; version 3 adds the bounded branch/world envelope, while unsupported peers add no new branch context. The journey timeline distinguishes reader authority from generated prose. A terminal POST reports `saved`/`skipped`; older-response journal confirmation and user+novel-scoped same-tab `sessionStorage` preserve an ambiguous action/key until terminal. A confirmed principal transition synchronously clears private query/chat state before exposure; late old-principal mutations only invalidate/refetch active current-principal truth and never cache their response. Successful authentication keeps the confirmed principal's recovery records and removes other principals'; logout, successful account deletion, missing credentials, or confirmed `401`/`403` clears private cache and all recovery records. Transient auth/deletion failure retains them. Successful shelf removal clears only the current user+novel record; failed removal retains it, and unrelated storage remains untouched. Version 4 binds every new chat claim to the exact `WorldState` fingerprint returned with its one-snapshot context and rechecks it after generation; a branch or world commit during provider work leaves zero committed chat messages and no `done`. The final Narrative read and Agent commit remain separate service transactions, so cross-service linearizability is not claimed. Visibility beyond explicit IDs or the bounded scan is unsupported outside `h4-journey-qualification-v1`; the registered explicit-witness slice still lacks its judged live provider/lifecycle quality and human accessibility evidence | H4 |
| Scene action menu | Structural preview | The open-world reader shows three deterministic scene suggestions plus free input. Suggestions use only the current admitted source catalog, open eligible threads and confirmed living co-present characters; sparse scenes use self-directed intents without inventing facts. Choosing a suggestion prepares an editable draft, and a separate explicit execution submits through the existing turn path. Free input needs no type or target selection. The full action/target controls, advanced D20 preview and optional action-type hint remain in a collapsed detail section. Material scene changes require fresh confirmation of edited drafts and discard untouched prefills; equivalent refetches preserve drafts, while changing reader/novel/player clears them. Recovery locks and exact-request replay remain authoritative. Deriving scene suggestions makes no provider call and does not qualify narrative quality | H4 |
| Local action-type suggestion | Optional, unqualified aid | With a separate Laya (Jev) URL and key configured, an owned self-mode open-world reader can request a type hint for a bounded intent. The browser never changes or submits an action from a hint; existing server checks still validate every selected type and target. This hint path receives only the intent and candidate type descriptions. Uncertainty, failure, or missing configuration leaves manual selection available. Local examples and deterministic checks do not establish representative Chinese accuracy or latency | H4 |
| Novel-specific D20 advanced mode | Optional, unqualified preview | Narrative remains the default. An explicit request lazily generates one immutable template per canonical-model version and exact schema/prompt-version binding, shared across authorized readers of that binding. Existing v1 templates retain their cited-chapter unlock rule. New v2 templates select only fixed server-owned basic capability keys and bounded numeric values from at most 64 stably ordered whole-book `world_rules`; dictionaries provide labels/descriptions and source chapter references are provenance only. V2 requires a ready novel and positive progress; existing narrative, target, event, and hard-rule guards remain. The three-claim ceiling is shared across prompt versions under a canonical-novel lock. Advanced turns retain server-owned hard validation and dice authority. When paired Laya (Jev) settings are present, one bounded semantic classification may select impossible, automatic success, or a difficulty band; absent configuration, uncertainty, and errors fall back to the template DC. Classification and resolution are fenced and frozen in the existing world-turn record before DeepSeek prose; replay reuses the frozen result. No die is shown as evidence for no-check outcomes, and impossible actions follow failed-check mutation clearing. Context is limited to the reviewed allowlist and size cap; it excludes novel full text, scope UUIDs, history, future-event lists, dice, and results. The classifier probability is uncalibrated. V2 source and local validation are separate from paid-provider semantic qualification; current exact-head CI, merge and private deployment evidence is tracked in [issue #422](https://github.com/Wisdoverse/novelworld/issues/422). Full D&D rules, arbitrary free-text guarantees, representative live semantic quality, paid comparison, and human semantic-quality approval are not claimed. See [ADR 0009](./adr/0009-bounded-laya-d20-adjudication.md), [ADR 0010](./adr/0010-versioned-basic-game-rules.md), and the [ADR 0001](./adr/0001-source-bound-advanced-game-rules.md) | H4 |
| Reader-confirmed series worlds | Structural preview; qualification pending | Novel owns private reader series, stable source identity, an optional write-once confirmed background, and optional exact immutable safe source-template snapshots. A reader may create/associate a series before confirming a shared setting; while pending, no setting or shared D20 rules are exposed. The reader may confirm a supplied background at creation or later in a separate action; the nonempty result is fixed once. A reader-requested private read-only background draft reuses the source book’s persisted LLM world summary, source-cited whole-book Canon setting facts, and named character relationships, is bounded to 2,000 characters, and requires the reader to review and explicitly confirm it; preview performs no new provider call or write. For a pending series, an explicit read can combine the saved extraction of every confirmed Ready member (at most 16), reporting included members; it fails rather than silently omit unavailable members and makes no new provider call. The resulting 2,000-character editable overview can retain different per-book changes, and target-book Canon takes precedence during play. The reader removes spoilers or book-only plot details before write-once confirmation. Manual entry remains available when extraction is missing. Series creation never generates rules; it may freeze an already-ready source template, but that snapshot cannot provide shared D20 rules until background confirmation. If no template exists, an explicit source-book request after confirmation may freeze one ready v2 template. After confirmation but before D20 is ready, narrative-only background sharing works and D20 is unavailable to every member. Laya may suggest a bounded nonspoiler match using metadata and chapter-1 location/faction names; an internal source-evidence heuristic may suggest a candidate after Laya abstains, independent of uploaded titles. Whole-book names stay inside Novel and ambiguous or oversized scans abstain. A separate reader-requested DeepSeek second opinion uses one durable dispatch and cached safe results. The reader confirms associations and can choose manually. Narrative consumes source rules and target canon separately, freezes only a confirmed setting with each bound profile/session, and does not share player attributes, inventory, progress, or checks. Reassociation preserves old bindings and replay. [Issue #442](https://github.com/Wisdoverse/novelworld/issues/442) owns deferred-rule delivery; source, CI, deployment, and representative quality are reported separately. Migrations 0031/0032/0033/0034 are additive and do not add a release barrier; matching Novel, Narrative, user-service operation support, and frontend versions are required. See [ADR 0011](./adr/0011-confirmed-series-worlds.md) | H4 |
| Community series suggestions | Structural preview; qualification pending | Explicit default-off per-series consent permits live aggregation of current membership pairs. Exact canonical IDs support readers reusing shared-catalog books; separately uploaded copies/editions are not merged. A pair needs three other distinct opted-in accounts, without conflicting grouping; every recipient-series member needs direct evidence. Only one unambiguous recipient-owned Ready-shelf candidate may be returned, without donor identities, counts or private content. The recipient confirms grouping and shared background separately; no provider dispatch or recommendation cache is used. Withdrawal, regrouping, shelf removal and account erasure affect subsequent reads; export includes current consent. Accuracy, anonymity, abuse resistance and scale remain unqualified. See [ADR 0012](./adr/0012-opt-in-community-series.md) | H4 |
| Assume a canonical character identity | Fail-closed legacy compatibility path | The primary actor is an original `PlayerEntity`. Character identity is limited to in-character conversation and exact read/replay of a branch result already committed in self mode; Player/open-world endpoints, new or cached narrative-node perspective, new nodes, and new choices are unsupported and refused before provider/write work. Character WorldState is choices-only; a persisted character chat claim receives only an opaque causal revision from Narrative and never receives or injects Player branch/world context, even after a concurrent switch to self. Its history is restricted to completed, persona-proven turns for the exact same persisted character identity, and it omits unprovenanced mid/long/permanent/semantic memory plus derived projection. Pre-contract unmarked chat remains exportable but is absent from every online history/prompt/count/replay path. `h4-journey-qualification-v1` qualifies only this bounded compatibility smoke; durable node identity-provenance, general cross-service identity revision, and arbitrary concurrent or long-lived switching are unsupported outside that slice rather than H4-v1 release blockers | H4 |
| No spoilers | Structurally bounded, not guaranteed | Server-owned progress filters lore, committed memory, and the public character-persona read model. The legacy relationship graph retains its exact-full boundary. The new `source-v1` view requires complete matching chapter evidence and source-proven endpoint names, with a final owner/progress recheck. Both use `private, no-store`. The browser withholds cached source relationships while progress is unknown, loading, refetching, or in error. Agent's Canon v1 goal/relationship projection is also exact-full only because its whole-item descriptions are not chapter slices; partial or rewound requests fail closed before provider I/O. New character facts are content-filtered to explicit witness provenance and stored at the committed session's canonical source high-water; the pre-contract permanent/importance-7/UUID-v4 producer class is retained but quarantined from every direct and semantic prompt path. Character prompt construction omits derived context whose source high-water is missing or later than current progress. World endpoints also return a content-free typed conflict while progress is behind. The supported managed Docker path drains legacy Narrative, Novel, and Agent processes before the relevant 0021/0024/0025/0030 semantic migrations and refuses adoption/upgrade/marked-restore/rollback paths that would revive a pre-barrier writer or reader. In particular, it cannot restore a pre-0024 Agent or Novel release after 0024, or a pre-0025 Agent release after 0025, and it cannot run an old Novel writer after 0030, without a separately approved compatibility procedure. A legitimate legacy row in a quarantined class can be hidden, and an untrusted model can still produce incorrect text. Canon grounding and world-summary live behavior plus export-wide spoiler safety have not yet been proven under one equivalent progress boundary | H3, H4 |
| Retry/restart without duplicate committed chat, world, or import authority | Structurally verified at persisted boundaries | Chat and world turns fence logical keys and replay committed results. One database authority slot spans an in-progress world turn and a committed `pending` projection; exact-key replay or Narrative's bounded periodic scan retries eligible rows through the same idempotent memory fact. Identity/progress-ineligible or invalid rows remain `pending` and are durably rotated so they cannot starve later rows; post-commit identity or visibility races return a content-free unknown outcome. The browser scopes the bounded action/key by user+novel in same-tab `sessionStorage`, retains it across failed post-commit confirmation, and clears it only on terminal result/rejection or principal lifecycle. When browser storage is blocked, a stable open-world view exposes the same-session, semantically valid `in_progress` action/key for explicit replay; completed turns remain journal-owned, and expired-lease supersession still applies. The H4-v1 90-second live dependency-recovery drill remains an H4 gap; sustained long-window recovery/SLO observation remains H5 | H1, H3, H4, H5 |
| Complete export and deletion | Structurally verified within the documented application boundary | Provider/operator data and non-atomic backups remain outside the portable export and application erasure boundary | H2, H5 |

An import job allows three claims in total. A competing claim leaves a live
final lease intact. Its owner can renew the lease and finish the import.
If the final attempt fails or its lease expires, the next claim records
`budget_exhausted` on the job and sets the unfinished novel to `error` in the
same transaction. Further claims preserve that result.

A world turn commits before Agent stores its memory fact. If Agent's reply is
lost, Narrative checks the protagonist's role again during recovery. A reader
can rewind to a chapter that still includes the turn's source but hides that
role. The journal can then record `skipped` for a fact that Agent already
saved. The original turn and the single fact remain in place.

The open-world reader shows the current scene before the chapter reference.
Its character list, character targets, and chat entry use only living characters
named as actors in the latest committed turn's event at the player's current
location. An absent or stale event leaves the list empty; this is encounter
evidence, not a persisted NPC location or a guarantee of an NPC action every
turn. Failed D20 actions require no successful ally, oppose, or thread effect.
For new world turns, one generation selects at most four relevant living
characters. A committed successful turn requires their actor-attributed events;
missing events may be filled from an eligible frozen canon event or goal. On a
failed advanced check, model-proposed effects are discarded and only the
neutral failed attempt plus source-backed character continuations are stored;
characters with no source-backed continuation receive no invented action.
Each committed action advances that reader's turn number and world time by one,
including an unsuccessful D20 check. A rejected action preserves the world
state. A reader who still has access can repeat the exact completed request
with its original key to retrieve the saved result.

The turn journal returns up to 100 committed turns in order. Within one source
chapter, replay from the preceding world checkpoint uses each stored action,
transition and dice check, if present. To cross a chapter admission during
replay, use the admitted source at that point or resume from a later checkpoint.

Only successful Travel moves the player, and its destination must match the
visible place that the action targets. Narrative clears proposed destinations
for non-travel actions and failed checks. Replay rejects invalid stored
destinations before any world state changes. The domain tests cover target
eligibility, proposal normalization, and stored destinations for all eight
action kinds with fixed proposals and in-memory world state.
[Narrative domain tests](../services/narrative-service/src/domain/entities/world_session.rs)

The [failed targeted D20 check property](https://github.com/Wisdoverse/novelworld/issues/762)
extends the fixed examples from [#457](https://github.com/Wisdoverse/novelworld/pull/457).
It checks 128 matched prefixes across four rotations of Ally, Oppose,
Advance Thread, and Resolve Thread and eight proposal masks. The masks
toggle target effects, inventory and knowledge, and other proposed world
changes. Each pair compares normalized transitions, complete canonical
state, and frozen checkpoint replay. The property also checks player state,
source-backed actors, clocks, and canonical mainline advancement. Four
successful controls still require and apply the target effect. Restoring
the unconditional success requirement or dropping inventory normalization
breaks the property. This is provider-free domain evidence. PostgreSQL
exactly-once behavior has separate evidence.

Each template's initial attribute scores stay within 8–15 and a fixed point
budget; readers may redistribute points only within that budget. Checks use
`floor((score - 10) / 2)` as the modifier. A successful advanced turn may change
a bound attribute by −2..+2 only with an indexed player event and reason, and
the committed score stays within 1–20; failed checks discard proposed changes.
Later checks use the committed score. After confirmed admission of the adjacent
source chapter, the reader leads with the new scene and the player's recorded
location. A current original opening is labeled as a reference. A current
generated opening is labeled as part of the player's timeline. A pending,
failed, or stale chapter read never supplies an original fallback. The previous
turn's complete narrative remains visible once, with a journal link back to it.

An ambiguous world-action response keeps the original user/novel-scoped key.
A successful turn POST also keeps the key until a refreshed world view for
the same user and novel reaches the committed turn. A terminal POST can
confirm its memory projection after the bounded journal drops the turn.
If a same-tab reload cannot restore the world while that key is stored,
the reader pauses new actions and automatically retries the world read.
The reader automatically confirms an unresolved key through the read-only
`GET /narrative/{novel_id}/world/turns/{turn_id}` endpoint. It returns only owned
status metadata with a five-second deadline and private, no-store caching.
While confirmation is pending, the reader shows localized recovery status.
Durable failure releases the lock only after the fresh world is visible. The
reader then explains that the action left the world unchanged. Completed turns
also require a terminal memory projection and the committed revision. Missing
records, read errors, active turns, and pending projections keep the key.
During the confirmation refresh, another read can change the cached world
or verify that its request is still unresolved. The reader then keeps the
confirmation status and checks again through read-only polling. The visible
world keeps control of the recovery key while it shows an active turn or
pending projection.
A late foreground world read cannot replace the cached turn or admitted
source chapter with a lower value on the same owned player timeline.
Equal turn and source values still allow new recovery state to appear.

Confirmation never reserves a turn or calls a provider. A separate explicit
same-key resume preserves recovery for crashed or unreserved actions and
remains subject to mutation/progress locks.

For H4, server-authoritative checks are the ones the runtime can execute:
identity/ownership, membership of supported targets, death,
location/thread availability, source-progress bounds, state revision, turn
order, idempotency, strict field shape, and numeric/list ranges. Item targeting
is unsupported and rejected as an unknown field; generated inventory is
shape-bounded state, not a canonical item catalog. Free-text `hard_rules`
prose constrains generation quality but cannot grant authority or substitute
for validation. Hostile instructions remain quoted untrusted input and cannot
bypass those listed checks. Semantic canon, spoiler, and agency correctness is
qualified through the frozen H3 plus independent-human corpus, not claimed as
general server-side natural-language enforcement. NovelWorld does not claim a
keyword blacklist or a general natural-language rules engine.

Novel and H1 evaluation share Canon's name key for character extraction.
The key joins whitespace-separated words with one space and uses Unicode lowercase.
The merge keeps the first profile's display name and the first occurrence of
each distinct source spelling. ASCII case variants share one spelling.
Case variants of names containing non-ASCII characters and spellings with
different internal whitespace remain distinct.
Canon's prompt lists the first spelling of each alias key per character and
omits aliases that share the display name's key.
The character list must fit the 16,000-byte limit.
Canonical names take precedence over aliases.
A shared alias alone cannot merge two characters, and an ambiguous alias cannot resolve a relationship endpoint.

A partial character response identifies the character with
`id`, `novel_id`, a canonical `name` proven in its first-appearance source
chapter, and `first_appearance_chapter`. Alias-only evidence does not authorize
that name. Source proof uses the earliest eligible occurrence in that chapter.
ASCII names use case-insensitive matching and require token boundaries.
Other names require at least two Unicode scalar values and match exactly.
A longer known name or alias disqualifies any occurrence it fully covers,
including overlapping occurrences. A later independent mention still counts.
Partial reads recheck the stored first-appearance chapter for existing imports.
If that chapter has no eligible mention, the partial response omits the character.
This lexical rule does not establish semantic identity; representative
live extraction/identity qualification remains open. A full response is
available only when the novel is `Ready`, has a positive chapter count, and
persisted progress equals that count; it carries
`persona_source_chapter_high_water` plus the exact validated `world_summary`,
and omits `system_prompt`. Its summary must contain 1 to 2,000 characters.
For an eligible self reader before the final chapter, `?chapter_chat=true`
adds the saved chapter in `chapter_chat_through`. The detail response also
includes a literal first-appearance excerpt in `chapter_chat_v1`. Agent
validates this source before using the early prompt. The browser supplies
its displayed chapter and identity when it sends a message or reads history.
If another tab changes that view, Agent withholds the reply. After a context
conflict, the browser hides chat content and pauses sending. It reads saved
progress and follows the saved chapter without writing progress. In the same
view, it reloads visible history before restoring chat and never resends the
conflicted message automatically. A reader can view eligible history even
when they cannot send a new message. A rewind hides messages and summaries
that used later chapters.
Character list/detail responses use `Cache-Control: private, no-store`. The browser
rebuilds both partial and full objects from an explicit field allowlist and
derives the selected character by id from the latest query result; these are
cache/race fences, not authorization or provenance checks.

A pre-contract canonical identity whose stored name is supported only by an
alias can remain readable at full completion, but after a rewind its progress
read fails closed with `reader_identity_unavailable`. New alias-only identities
cannot be selected. The browser offers an explicit switch back to self
identity; the GET path never rewrites the database. This narrow compatibility
behavior does not establish a global spoiler guarantee for relationships,
world summaries, or account export.

For the branching row, “inconsistent legacy state” includes any non-bijective
relationship between durable `user_choices` and the node-keyed JSONB choice
projection: missing, duplicate, unkeyed, malformed, or field-mismatched entries
fail closed at Player creation, open-world entry, choice commit/replay, and
world-turn reservation/completion. No request-path repair is claimed; affected
legacy data requires an explicit, auditable migration.

After a successful session refresh, the browser's shared HTTP client replays the
protected request once and returns the replay's result. An ordinary resource
`403` preserves the renewed credentials, private cache, and pending reader work.
A replayed `401` can still invalidate the session if it used the current access
token. The browser treats `401` and `403` from session verification at
`/api/auth/me` as invalid session responses.

For the private browser-state claims, delayed protected responses are fenced by
their initiating bearer and, where known, principal. An older `401`, identity
refresh, deletion, or export cannot clear or expose the newer session; export
bytes are dropped before inspection/download after a principal change. A shared
`auth_token` change from another tab clears in-memory query/chat state and forces
authoritative re-authentication. This does not claim cross-device session push
or server-side revocation notification.

## Resolved documentation conflicts

These decisions replace contradictory prose; they do not claim the missing
runtime outcome exists.

1. **Specification authority:** `SPEC.md` is the candidate normative target,
   not a conformance certificate. A statement is current only when runtime
   evidence supports it.
2. **Formats:** paste, TXT, EPUB, and PDF are accepted within the limits above.
   File upload supports up to 50 selected files, sent sequentially in requests of
   up to five files and 40 MiB each;
   batch titles come from file names, with one optional shared author and mode.
   Acceptance is separate from semantic-quality qualification.
3. **Language:** language-agnostic architecture remains an aspiration. The
   current Chinese-only narrative validator prevents an any-language journey
   claim.
4. **Source retention and reprocessing:** original uploaded bytes are retained
   only when S3 is enabled. With retention, imports accept at the `source`
   stage and the claimed job replays the retained object to rebuild chapters
   before any provider work; without retention, chapter splitting stays
   request-local and re-upload remains necessary before the chapter boundary.
5. **Avatars:** NovelWorld stores provider-returned URL metadata and does not
   own or export the provider's image bytes. Avatar failure or the 30-character
   cap does not block import readiness.
6. **Narrative nodes:** detection may batch chapter summaries and choices may be
   generated when requested. Runtime choices are per-user because generation
   receives private Player/world/mode context; legacy shared nodes are accepted
   only for exact replay of that user's already-committed choice. Node cache
   writes are first-writer-wins, and a final WorldState read suppresses options
   invalidated concurrently by Player sealing, a choice, or open-world entry.
   Product behavior, not one LLM call per chapter, is the contract.
7. **Permanent memory:** permanent means exempt from normal compression or
   promotion while its account and novel exist. Its embedding is an optional
   search projection because the existing schema is nullable and direct
   retrieval remains authoritative. This changes no retention rule: account or
   novel deletion still erases the fact. Migration
   `0021_world_turn_memory_projection.sql` adds per-turn projection state,
   acknowledgement time, and one unresolved-turn authority slot. At first
   adoption, pre-contract completed turns become terminal `skipped` because
   their character-witness provenance cannot be proved; no historical fact is
   invented. Pre-contract memory rows remain available to export and ordinary
   lifecycle deletion because the exact historical protagonist cannot be
   reconstructed safely. Agent prompt consumers instead quarantine the former
   producer class (`permanent`, importance 7, UUID version nibble 4) from both
   direct and semantic retrieval; this can conservatively hide a legitimate
   legacy row in that narrow class. Replaying 0021 validates the contract but
   MUST NOT terminally skip a new-protocol pending turn. Migration
   `0024_persona_provenance.sql` adds nullable provenance markers to chat turns
   and derived memory. Existing rows deliberately stay null and remain
   exportable/deletable, while every online history, prompt, count, replay, and
   Mid/Long retrieval path excludes them. A new derived summary is written only
   after all actual source messages prove a bounded marker, and stores their
   maximum marker.

   Direct layer reads sort by importance, creation time, then memory ID, all
   descending. The unique ID breaks ties, so consecutive repository offset
   pages cover one unchanged eligible set exactly once. The Agent HTTP endpoint
   allows limits from 1 to 100 and offsets from 0 to 10,000. The migrated
   PostgreSQL repository test checks the order across page sizes and for the
   self-mode prompt's first five Mid summaries. Writes or progress changes
   can change later pages. Semantic retrieval has a separate order.

   Migration `0025_chat_world_revision.sql` adds the nullable 32-byte causal
   revision to chat claims. It preserves historical completed/failed nulls
   without inventing provenance, converts only legacy null `in_progress` rows
   to `failed/causal_revision_unavailable`, and requires every subsequent
   in-progress claim to carry an exact revision. New Agent code rejects legacy
   null replay, refreshes the revision on a safe same-key reclaim, and fences
   completion on the persisted digest.

   The current release sequence, required barrier set, and marker durability
   rules have these owners: the Deployment row in
   [Current envelope](#current-envelope), the
   [production upgrade procedure](../DEPLOY.md#生产升级与回滚),
   [Operations](./OPERATIONS.md#advanced-d20-entry-reports-unavailable), and
   `schema_barrier_migrations` in [`release.sh`](../infra/docker/release.sh).
   Migrations 0021, 0024, and 0025 are the memory barriers in that set. The
   following details add to those owners. They describe each command when
   every check and step succeeds. If a check or step fails, outcomes described
   after that point are not guaranteed:

   - An installation whose release tooling predates a barrier first needs a
     control-only release with the new script. Its target keeps each barrier
     that the active release contains. It omits each barrier that the active
     release does not contain. A successful migration run applies every
     migration file in the target, so a later barrier that the target includes
     is applied during the control-only deployment. For example, a post-0024
     installation that adopts 0025 keeps 0021 and 0024 in the control-only
     target. That target omits 0025 and every later barrier that the
     installation has not applied. The migration release follows.
   - On the supported managed Docker path, a post-0024 database must not run a
     pre-0024 Agent or Novel release. A post-0025 database must not run a
     pre-0025 Agent release. Crossing those barriers requires a separately
     approved compatibility procedure.
   - Experimental desktop archives must not reuse a newer data directory with
     an older archive.
   - Normal restore and healthy rollback delete an unmarked candidate before
     they write the exact marker. They use the same durable finalization
     barrier. New rollback reuses the schema-transition promotion protocol.
   - A restore that finds the `schema-transition.pending` marker deploys only
     that exact release and does not fall back to the current release. That
     restore rejects a different staged candidate, and a missing candidate file
     does not make it fail. It promotes the release only after migration replay and the health
     and readiness checks succeed.
   - The legacy `rollback.pending` marker is compatibility recovery only.
     `adopt`, `upgrade`, `restore`, and `rollback` attempt that recovery while
     they acquire the release lock and continue only after it succeeds.
   - When a marked restore promotes an interrupted upgrade target, the former
     current becomes previous. When the target is already current, the
     existing previous stays. Initial adoption rejects an impossible previous
     release.
   - Any separately approved compatibility procedure must preserve existing
     nullable-embedding facts. It must not treat legacy generated-prose rows as
     authoritative structured facts.

   New journey facts use the committed session's unlocked-through chapter as
   their conservative source coordinate.
8. **Character identity:** `self` with a durable original `PlayerEntity` is the
   primary open-world mode. Character identity is a fail-closed compatibility
   mode for conversation plus exact read/replay of an already committed branch
   result. Player/open-world endpoints and every new node/choice are refused
   before provider/write work; character-mode WorldState is choices-only and
   internal V4 context contains only an opaque causal revision, never Player
   branch/world content. Durable identity-provenance keys, general cross-service
   identity-revision fencing, and arbitrary concurrent or long-lived switching
   are unsupported outside the bounded H4-v1 compatibility slice (SPEC §8.2),
   not release blockers for that slice.
9. **Prompt injection:** prompts delimit untrusted source/user content and model
   output is validated before authoritative transitions. Prompt text cannot
   guarantee model behavior or authorize an operation.
10. **Cancellation:** no user-visible cancellation guarantee exists. H1 may add
    one only with durable state and recovery semantics.

## Change and qualification rule

Changes to this envelope require a reviewed Roadmap issue and must update the
product claim, SPEC target, runtime behavior, and evidence together when they
are affected. Thresholds and supported slices must be approved before the
change they judge; a candidate cannot weaken its own gate.

The approved [`qualification policy`](./QUALIFICATION_POLICY.md) defines the
initial journey slices, hard guardrails, evidence classes, and threshold
approval process without claiming that a live slice has passed them.

The clause dispositions and their owning horizons are recorded in the
candidate [`SPEC conformance ledger`](./SPEC_CONFORMANCE.md). That ledger and
this contract do not by themselves complete H0: the clean-checkout verification
entry point and independent maintainer, product, security, accessibility, or
legal review remain separate gates where applicable.
