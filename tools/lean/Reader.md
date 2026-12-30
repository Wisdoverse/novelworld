# Reader decisions

A delayed confirmation preserves a newer foreground recovery view. Narrative
exposes an active turn only if it matches the displayed world and remains
legal. Chat requires the claimed revision at its last revision read before
commit. Advanced player entry requires a ready template and an exact
allocation. Novel exposes the legacy relationship graph at exact completion
through its final progress read.

Run `bash tools/lean/check.sh` with the [pinned Lean toolchain](./lean-toolchain)
from the repository root. The Reader family uses independent modules and
Lean's bundled libraries. The source sync revision is
`daa0addb43b6a7677f75e20d748ee8d187e41def`.

## Read-only confirmation and pending keys

[ReaderRecovery.lean](./ReaderRecovery.lean) separates the confirmation status
from publishing a refreshed world. In
[`useWorldTurnConfirmation`](../../frontend/src/entities/narrative/api.ts),
a matching `failed` result or a `completed` result with a saved or skipped
projection triggers a world GET. An unresolved confirmation makes no world
write. Publication compares both player and world scope, object identity, data
update count, turn number, and update time. An unchanged object with a changed
count also blocks replacement if it contains a recoverable turn or pending
journal entry. A duplicate idle read alone permits the confirmation refresh.

Both publication sites in #1067 compare the turn and effective source
chapter on the same owned player timeline. Foreground reads retain the
cached view if either coordinate regresses. The terminal receipt also
withholds its refreshed view when this comparison blocks publication.
Equal coordinates still permit a different foreground recovery state. The model assumes a valid decoded world and matching timeline IDs.
[The source before #1067](https://github.com/Wisdoverse/novelworld/blob/9e53cc7f960e9eb361e24a506317acb81951a91d/frontend/src/entities/narrative/api.ts)
checked scope but allowed a late foreground response to replace a confirmed
snapshot. Run `pnpm --dir frontend test src/entities/narrative/api.test.ts`
to check both orders and the query cache.

The counterexample to the old revision check uses equal turn numbers and
timestamps. The delayed idle response replaces a view that contains an
active turn. The first fix (`f6e488ae`) compared cache references. A foreground
read that preserves the same reference still needs the update-count check
from `f8aa6dc1`. The proof uses opaque object identities and read counters as
observed by the hook. It assumes correctly parsed server timestamps and
does not model React or TanStack Query scheduling.

[`pendingRequestFromView` and the dashboard effects](../../frontend/src/widgets/world-dashboard/ui/WorldDashboard.tsx)
prefer the server's pending journal entry over a recoverable turn. A valid
server request can replace stale local storage for that reader and novel.
A clear operation preserves a stored request with a different key and a
local request in a different scope. A matching terminal journal entry can
clear the local key if the server has no pending request. A confirmation
clear also waits for a successful refresh in scope, the parent to render the
same turn and timestamp, and the refreshed view to have no pending request.
Completed confirmation requires at least one turn of advance from the
original request. The model uses requests accepted by the
[storage validator](../../frontend/src/shared/lib/worldTurnStorage.ts).
It leaves malformed JSON parsing and unavailable browser storage outside
the state model. A published confirmation refresh comes only from the
terminal branch of the hook.

A POST with an unknown outcome keeps the key. An explicitly rejected POST
clears the attempted key and unlocks the form when there is no other
authoritative request or pending mutation. The error classification follows
[`isWorldTurnOutcomeUnknown`](../../frontend/src/entities/narrative/api.ts).
The separate [API interceptor](../../frontend/src/shared/api/client.ts)
can refresh once for a protected request's 401. On replay, a 401 for the
still-current bearer clears the session. A resource 403 keeps the session
and does not refresh. A late 401 with an old bearer preserves the new
session. `Session.afterResourceResponse` models the invalidation decision
after the refresh path has resolved. The model uses opaque bearer identities
and leaves refresh request coalescing, credentials, and redirect delivery
to the client tests.

Run the frontend suites from `frontend`. The narrative suite includes both
foreground/confirmation orders, replacement keys, and structurally shared
active and idle views. The dashboard suite includes the durable failed
confirmation, protected stored keys, projection pending, and terminal
rejection. The client suite checks replay status 401 and 403 separately.

```bash
pnpm test src/entities/narrative/api.test.ts src/widgets/world-dashboard/ui/WorldDashboard.test.tsx src/shared/api/client.test.ts
```

## Successful source recovery

[WorldBusyRecovery.lean](./WorldBusyRecovery.lean) also models #1058.
The [pre-fix hook](https://github.com/Wisdoverse/novelworld/blob/e9415c492ecdc81bfeb1198fbd08b74f44639807/frontend/src/features/world-source/model/useWorldSourceProgression.ts#L225-L237)
published a successful source recovery while an older open-world read could
still finish. The [current hook](../../frontend/src/features/world-source/model/useWorldSourceProgression.ts)
cancels the exact progress, open-world and world-state queries before
publication, then rechecks reader and route, progress freshness, and world
revision. The model assumes cancellation prevents an earlier read for the
same query key from writing back and that publication follows the final
checks synchronously. Given a current successful admission, an older
bootstrap cannot restore the source that let the same terminal turn admit
again. A newer cached progress observation blocks publication. Cached character
mode also blocks publication at an equal timestamp because
[`set_identity`](../../services/novel-service/src/infrastructure/persistence/pg_progress_repo.rs#L126-L147)
does not update `last_read_at`. The model's `cachedSelf` accepts a
same-scope self observation or the absence of a same-scope cached value.
The direct and receipt paths compare the four-digit UTC calendar prefix
and the right-padded nanosecond fraction. The service emits no fraction
or three, six, or nine digits followed by `Z`. The model assumes a valid
calendar prefix that orders whole seconds and a fraction below one second.
It proves that comparing the two components agrees with comparing the
full instants. The hook tests cover the wire representation and
preserve a same-scope cached character when a receipt supplies self.
These timestamps order observed snapshots rather than database commits.
The witness keeps the bootstrap live and restores the old eligibility. The
model does not describe network timing or durable writes.

Run these checks from the repository root.

```bash
lean -j1 -DwarningAsError=true tools/lean/WorldBusyRecovery.lean
pnpm --dir frontend test src/features/world-source/model/useWorldSourceProgression.test.tsx
```

## Displayed authority and chat revision

[ReaderAuthority.lean](./ReaderAuthority.lean) follows
[`open_world_view`](../../services/narrative-service/src/application/handlers/mod.rs).
A recoverable turn must match the displayed turn, the effective source
chapter, and the action gate. A missing expected source chapter matches
only a legacy world without an admitted source. Source visibility checks
use a saved self-reader progress record and the maximum of the stored player
checkpoint, committed choices, and effective source high-water. Each
successful view attempt used matching world fingerprints and visible progress
at both reads. The handler may retry a changed fingerprint once. The proof
covers the successful attempt's publication conditions.

[`validate_world_action`](../../services/narrative-service/src/domain/entities/narrative_node.rs)
and [`WorldAction::validate` and `WorldSession::validate_action`](../../services/narrative-service/src/domain/entities/world_session.rs)
check the committed checkpoint, bounded trimmed text, and the target's
membership in the effective context. Thread advancement and resolution
also require an open thread. Character actions require a visible UUID that
is alive in both the canonical context and the session. The model uses
the character count, trim equality, and disallowed-control result from
decoded text. It assumes decoded and structurally validated world data,
well-formed identifiers, correctly scoped repository reads, and the world
fingerprint as an opaque identity.

The [world action form](../../frontend/src/features/world-action/ui/WorldActionForm.tsx)
at `78e55dca3e674431849724c21dbc1979c17e6846` applies a separate display
gate to investigation events. `investigation_event_citations` assumes a
decoded view with chapter numbers, a matching admitted event ID, and the
scheduled or delayed status predicate. It proves that a displayed event
needs both citation lists to be nonempty and every chapter on both sides
within the effective high water. The `[2, 3]` witness rejects a future
citation even after a valid prefix. The model omits backend and ingestion
validation. Run `pnpm test src/features/world-action/ui/WorldActionForm.test.tsx`
from `frontend` for the rendered option regression.

The Agent
[`chat_stream_with_expected` and `chat_with_expected`](../../services/agent-service/src/application/handlers/mod.rs)
compare the final world revision to the claimed revision. A different
revision, unavailable context, or lost lease prevents commit on either
path. Only after a matching read and reading-lease confirmation can the
repository accept the atomic pair. An unbuffered stream can already have
emitted a delta before the final comparison. Requests with an expected
reading context or a chapter-chat projection buffer those deltas. The model
covers a new claimed turn after provider output. It does not cover replay
of a prior committed turn, provider output validity, or delivery after
commit.

```bash
cargo test --locked -p narrative-service --lib toctou_tests::open_world_view_recovers_a_context_valid_active_turn_only -- --exact
cargo test --locked -p narrative-service --lib toctou_tests::client_world_revision_is_the_claim_and_stale_requests_stop_before_provider -- --exact
cargo test --locked -p agent-service --lib chat_world_revision_histories
```

The Agent command uses the merged history test from #848. At the source sync
revision, its cases are in `changed_branch_revision_after_provider_commits_no_messages`,
`equivalent_visible_context_with_new_revision_streams_no_done_or_commit`, and
`unavailable_final_revision_commits_no_messages`.

## Stored world decoding

[WorldDecode.lean](./WorldDecode.lean) checks the source chapter high-water
and visibility decision after decoding. The model takes the choice maximum
and the exact validated player and session results, including errors, as
inputs. If the owned and borrowed decoders agree, the maximum and the
visibility result agree for every saved chapter. The player error has
precedence over the session error. The model does not establish Serde
agreement, validator behavior, or any authority read.
[High-water calculation at 7f4278c8](https://github.com/Wisdoverse/novelworld/blob/7f4278c8d6e1665ee609a2df3c9daa006baac637/services/narrative-service/src/domain/entities/narrative_node.rs#L144-L164)
and [visibility check](https://github.com/Wisdoverse/novelworld/blob/7f4278c8d6e1665ee609a2df3c9daa006baac637/services/narrative-service/src/application/handlers/mod.rs#L783-L839).

The #1118 equivalence replay checks 33 fixed cases and 34,992 single-leaf
replacements across two synthetic states. It compares exact typed results
or errors and verifies that decoding leaves the inputs intact.

The allocation laws separate common work and owned output from transient
work in each decoder. In the accepted [#1118](https://github.com/Wisdoverse/novelworld/issues/1118)
offline run, borrowing preserved both owned outputs and reduced allocation
requests and requested bytes in the complete high-water call. The table
reports original → borrowed. CPU and wall columns are medians of paired
borrowed-to-original ratios over 24 scored pairs per input.

| State | Input bytes | Requests | Requested bytes | Thread CPU ratio | Wall ratio | Faster CPU pairs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Absent | 177 | 0 → 0 | 0 → 0 | 0.987527 | 0.990378 | 17/24 |
| Small | 2,211 | 210 → 89 | 18,334 → 5,702 | 0.592803 | 0.592990 | 24/24 |
| Typical | 22,831 | 2,278 → 950 | 214,586 → 60,363 | 0.576389 | 0.457772 | 24/24 |
| Populated | 177,934 | 16,934 → 6,718 | 1,656,958 → 461,928 | 0.559581 | 0.492282 | 24/24 |

In the populated case the player and session retained 28,084 and 197,950
bytes at return in both arms. The result supports this local decoder change.
It does not measure storage, network, provider, or whole-turn performance.
Use #1118 for the frozen inputs, measurements, and concrete equivalence checks.

[ChoiceMaximum.lean](./ChoiceMaximum.lean) starts with each row's decoded
chapter or exact error. The stock reference
`17913b14f75c299566fb1937eec120bcf3a1ec3a` collects chapters before
taking their maximum. The fold in `latest_choice_chapter` preserves the
empty result, maximum, and first error, including after `i32::MAX`.
Every position has a witness where skipping that row hides an error.
The model preserves the choice, player, and session error order in
`source_chapter_high_water` and visibility at every supplied saved chapter.
JSON decoding, entry admission, and authority reads remain implementation
checks.
[World state methods](../../services/narrative-service/src/domain/entities/narrative_node.rs)
and [#1122](https://github.com/Wisdoverse/novelworld/issues/1122).

## Player entry

[ReaderEntry.lean](./ReaderEntry.lean) models the button and submit handler
in [PlayerEntryForm](../../frontend/src/features/player-entry/ui/PlayerEntryForm.tsx).
Pending and timeline locks stop submission in either mode.
An advanced submission requires a selected template, the exact number of
score keys, an in-range integer for each attribute, and the exact point
budget. The payload retains the selected canon, schema, prompt, and optional
series binding. A narrative payload requires the narrative mode. Empty
location choices initialize the location to null. A reader's explicit null
selection stays null when later choices are available.

The model takes the browser's constraint-validation result separately from
the handler. It checks that bypassing browser validation still cannot bypass
the form guard. The older handler before `0d142255` checked only the two
locks. A native submit event could therefore send the narrative fallback
while advanced mode was selected and the template was absent. The
model assumes a valid template with distinct attributes and the distinct
keys of a JavaScript score object. Integer scores and sums must lie within
the exact range used by the template.

The frontend cases use `requestSubmit`, exercise the disabled button and
bypassed browser constraints, and check binding, mode switch, and null
location. Run from `frontend`.

```bash
pnpm test src/features/player-entry/ui/PlayerEntryForm.test.tsx
```

### Shared series rules

The #953 checks follow source revision `17e953e8376ed0029be21aabfe0622d1cb5b98ec`.
The [series binding](https://github.com/Wisdoverse/novelworld/blob/17e953e8376ed0029be21aabfe0622d1cb5b98ec/frontend/src/shared/types/index.ts#L121-L131)
contains a series ID and a revision. The form [requests rules for the target](https://github.com/Wisdoverse/novelworld/blob/17e953e8376ed0029be21aabfe0622d1cb5b98ec/frontend/src/features/player-entry/ui/PlayerEntryForm.tsx#L25-L45)
and [loads the returned template and initial scores](https://github.com/Wisdoverse/novelworld/blob/17e953e8376ed0029be21aabfe0622d1cb5b98ec/frontend/src/features/player-entry/ui/PlayerEntryForm.tsx#L135-L164).
Its [submit handler](https://github.com/Wisdoverse/novelworld/blob/17e953e8376ed0029be21aabfe0622d1cb5b98ec/frontend/src/features/player-entry/ui/PlayerEntryForm.tsx#L66-L91)
uses the player's form data and local scores with the selected binding.

The model represents opaque IDs by distinct natural numbers and assumes exact
representations for revisions and version tags. It starts with the selected
template and decoded scores. `different_series_bindings_different_payload`
proves unequal payloads for successful advanced submissions with different
selected series bindings. `narrative_after_switch` also applies with a shared template and
edited scores still loaded. The tests cross two series IDs, two revisions,
and all five 20-point allocations between 8 and 12. They check the target
request, the complete callback payload and preservation of the supplied
source template. The extra revision is synthetic callback input. Service
issuance, server-side binding retention and rendered copy are outside the
Lean projection.

## Legacy relationship graph

[ReaderGraph.lean](./ReaderGraph.lean) records the read order of
[`list_available_relationships`](../../services/novel-service/src/application/handlers/mod.rs):
owned book, initial progress, its chapter, relationships, and final progress.
A non-ready book returns empty before any progress or relationship read.
The first progress read must be valid and at exact full completion before
the relationship read. After reading the graph, Novel checks the saved
progress again against the captured book. A rewind observed there prevents
exposure. A rewind after the last read can still occur before delivery.
The handler does not take a joint SQL snapshot or repeat the chapter read
after the last progress check. The model assumes the scoped repository
contracts for the book and progress reads.

```bash
cargo test --locked -p novel-service --lib application::handlers::reading_progress_handler_tests::legacy_relationship_progress_matrix -- --exact
```

The command uses the merged matrix from #865. At the source sync revision,
its cases are in `relationships_require_exact_full_progress_and_recheck_after_io`
and `non_ready_novel_never_reads_or_exposes_relationships`.

## Saved chapter on shelf reentry

When a reader opens a route that selects a chapter automatically, the
shared query client waits for that novel's pending writes and a successful,
idle progress read. Settling a write invalidates the exact progress entry
even when the reader is unmounted. A failed refresh offers Retry.

[ReaderRecovery.lean](./ReaderRecovery.lean) models the [#1165](https://github.com/Wisdoverse/novelworld/issues/1165)
decision under scoped pending writes, invalidation on acceptance before
settlement, and a refresh that reads the confirmed chapter. The model
checks that the selected chapter does not trigger a write against that
same observation. An explicit Previous can still save a lower chapter.
The [reentry tests](../../frontend/src/pages/reader/ui/ReaderProgressReentry.test.tsx)
use one query client and stubbed HTTP. The model excludes independent
clients, account switching, and navigation after selection.

## Existing-row initialization

[ReaderProgressFirst.lean](./ReaderProgressFirst.lean) covers the #1057
comparison at source revision `b5d063fe71068b6af90424dd5147e515dd50a891`.
The ordinary route calls `get_or_create`. The repository inserts with
`ON CONFLICT DO NOTHING`, then issues a separate SELECT. A read-first
shortcut returns the first observed row when it exists. Saved progress
already uses a read-only lookup.
[Repository](https://github.com/Wisdoverse/novelworld/blob/b5d063fe71068b6af90424dd5147e515dd50a891/services/novel-service/src/infrastructure/persistence/pg_progress_repo.rs#L20-L59)
and [handler](https://github.com/Wisdoverse/novelworld/blob/b5d063fe71068b6af90424dd5147e515dd50a891/services/novel-service/src/application/handlers/mod.rs#L3881-L3903)

The model fixes the user and novel key and starts with an existing row
observed by the first SELECT. It takes the scoped row at initialization
as input. In the blocked cases, READ COMMITTED and the observed wait
on the writer supply the resolved row. A held lock with no write leaves
the row as it was. The model assumes successful statements and no later
same-key write before the final SELECT. IDs and timestamps are opaque
values. The row includes chapter, identity kind, display name, character
ID, deviation mode, and both timestamps.

`same_row_iff_preserved` proves that stock returns the first row exactly
when the row at initialization still equals it.
`same_row_after_resolution` covers rollback and lock-only schedules.
A commit must preserve every returned field for the observations to agree. A committed deletion initializes chapter 1
with self reader identity, a fresh row ID, and the supplied deviation mode.
Both timestamps take the attempt time. The fresh ID distinguishes the
replacement even when the other fields match. `inserted_iff_absent`
records that separate effect. The witnesses include a rewind and an
identity switch at the same chapter.
[Chapter update](https://github.com/Wisdoverse/novelworld/blob/b5d063fe71068b6af90424dd5147e515dd50a891/services/novel-service/src/infrastructure/persistence/pg_progress_repo.rs#L61-L96)
and [identity update](https://github.com/Wisdoverse/novelworld/blob/b5d063fe71068b6af90424dd5147e515dd50a891/services/novel-service/src/infrastructure/persistence/pg_progress_repo.rs#L125-L162)

The #1057 PostgreSQL replay supplies the lock evidence. The INSERT waited
on a held rewind, identity update, or deletion while the ordinary SELECT
saw the prior committed row. The row-only control completed under the
held lock. The table SHARE control blocked the INSERT. The Lean model
takes these observations as assumptions. SQL scheduling, database errors,
deadlines, chapter availability, and later handler reads remain outside
its scope. [#1057](https://github.com/Wisdoverse/novelworld/issues/1057)

Run the focused check with the pinned Lean toolchain.

```bash
lean -j1 -DwarningAsError=true tools/lean/ReaderProgressFirst.lean
```

## Sealed world origin

[WorldOrigin.lean](./WorldOrigin.lean) models the membership check inside
[`WorldSession::validate`](../../services/narrative-service/src/domain/entities/world_session.rs)
from source revision `4721d1a68ea00054c5982a5d83abec0fe672d4ad` and the
forward scan in [#1129](https://github.com/Wisdoverse/novelworld/issues/1129).
Under stable full-record equality, searching the remaining suffix and
then the saved prefix on a miss preserves the stock membership decision,
including reorders and duplicates. Ordered subsequences need at most one
pass. A distinct prefix of 256 records needs 256 comparisons instead of
32,896. A two-record swap at the start of 256 can take 257 instead of
three. The model counts comparisons and assumes standard list iteration.

The Rust validator test crosses 14,641 hard-rule list pairs with unique
occurrence IDs. It includes valid reorders and requires the exact
sealed-origin error for same-ID rewrites. The runtime controls remove the
saved-prefix fallback or compare only hard-rule IDs. The separate extracted
helper replay checks 14,641 pure list pairs, including repeated records.

The frozen offline run measured complete `WorldSession::validate` with
24 scored pairs per workload. Median paired candidate-to-stock thread
CPU ratios were 0.691 for ordered extension (0.673 AB, 0.703 BA) and
0.611 at 256 (0.594 AB, 0.616 BA), with 24/24 wins each. The two-record
swap control was 0.961 (0.973 AB, 0.932 BA). No workload reached the
registered regression veto. These local runs cover validation and make
no storage, provider, or whole-turn performance claim.

```bash
lean -j1 -DwarningAsError=true tools/lean/WorldOrigin.lean
cargo test --locked -p narrative-service --lib domain::entities::world_session::tests::sealed_origin_membership_matches_stock_for_tiny_rules -- --exact
```

## Source drift

Compare each linked owner against the sync revision when changing its guards.
For example, inspect the cache, dashboard, and form decisions with:

```bash
git diff daa0addb43b6a7677f75e20d748ee8d187e41def -- \
  frontend/src/entities/narrative/api.ts frontend/src/widgets/world-dashboard/ui/WorldDashboard.tsx \
  frontend/src/shared/api/client.ts frontend/src/features/player-entry/ui/PlayerEntryForm.tsx
```

For the service decisions, also compare the linked Narrative, Agent, and
Novel handler and domain files. Move this guide's sync revision with the
proof only after rechecking the correspondence. Keep the existing browser,
handler, and repository tests. The Lean results concern the modeled
decisions under these assumptions. React scheduling, SQL snapshots, actual
reader identity, and provider outcomes require separate evidence.
