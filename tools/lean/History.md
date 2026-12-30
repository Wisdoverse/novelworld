# Reader history and committed memory

The source sync revision is `e689a5bc15bee0dc1c3d754ab72c00f590328901`.
Run `bash tools/lean/check.sh` from the repository root with the pinned
[Lean 4.37.1 toolchain](./lean-toolchain) on `PATH`. Recheck the source mapping
before advancing the revision. To audit dependencies, run `#print axioms` on
each named theorem in a scratch copy.

## Recent witnessed branch events

[OrderedBranchEvents.lean](./OrderedBranchEvents.lean) models the stock
Narrative selector at [`9f39bc65e10c0ebc7f90b533732a7512aef6d65d`](https://github.com/Wisdoverse/novelworld/blob/9f39bc65e10c0ebc7f90b533732a7512aef6d65d/services/narrative-service/src/application/handlers/mod.rs#L132-L184).
The stock selector stably sorts eligible events by chapter, choice UUID,
and source event index before keeping the last four. For the rejected
alternative in [#1178](https://github.com/Wisdoverse/novelworld/issues/1178),
strictly increasing choice chapters make that sort an identity on the
eligible sequence. Taking four from its reverse and reversing the result
recovers the same suffix. Other histories use the original stable sort.

The examples show why equal chapters with descending UUIDs and inversions
after an ordered prefix need the fallback. They also show that placing the
limit before eligibility can lose an older witness, and that equal complete
keys preserve stored order. On the strictly ordered path the result contains
the smaller of four and the eligible event count. In a single choice, any
event position can be the sole witness. The proofs take eligibility and
order-preserving UUID ranks as inputs. Rust tests cover the source high-water,
filter details, and wire projection.

The registered local selector trial measured a 130.71× dense thread CPU
speedup and 24 wins in 24 pairs. The empty case added a median paired
10.799 ns per call. The early-witness and unseen cases regressed 12.03% and
20.58% by median paired CPU ratio. All three regressed in both arm orders
and met the frozen veto. The stock selector stays in use. The trial timed
selection and result destruction with preloaded choices on one host.

```bash
cargo test --locked -p narrative-service --lib application::handlers::timeline_tests::branch_context_keeps_stable_cutoffs_for_guarded_ordering -- --exact
cargo test --locked -p narrative-service --lib application::handlers::timeline_tests::branch_context_matches_labeled_histories_across_scope_progress_and_ties -- --exact
cargo test --locked -p narrative-service --lib toctou_tests::character_context_v3_returns_only_committed_branch_facts_before_open_world -- --exact
cargo test --locked -p narrative-service --lib toctou_tests::character_context_v4_fingerprints_the_same_committed_branch_snapshot -- --exact
```

## Ordering a fixed set of eligible rows

[HistoryOrder.lean](./HistoryOrder.lean) encodes `find_recent` and
`find_by_character_user` in [the Agent chat repository](../../services/agent-service/src/infrastructure/persistence/pg_chat_repo.rs).
The SQL key is descending message timestamp, descending turn ID with nulls
last, character before user before any other role, and descending message ID.
The inner join excludes messages without a turn. Prompt assembly selects the
newest limited rows and reverses that prefix for oldest-first display.

In #1011, `find_recent` reduces the three persona and turn bounds from
`fac38a212a0c3b7ad5fb2eb89ab8d6e7881aed6f` to an inclusive persona range
against the turn chapter. The joined chapter equality and the message
progress ceiling already put the turn chapter at or below reader
progress. The explicit false default excludes null markers. The
`chat_requires_committed_scoped_evidence` theorem describes the
resulting visibility condition.

The key for `find_by_layer` in [the memory repository](../../services/agent-service/src/infrastructure/persistence/pg_memory_repo.rs)
is descending importance, timestamp, and ID. `find_permanent_candidates`
limits the UUID-v5 journey bucket by timestamp and ID and the legacy bucket
by importance, timestamp, and ID. The legacy bucket excludes UUID-v4 rows
with importance 7. It orders the union by bucket and then by
importance, timestamp, and ID. The proof uses order-preserving ranks for
stored timestamps and UUIDs. The distinct primary keys of eligible rows
separate every tie in the full keys. Semantic retrieval orders by vector
distance and has no modeled ID tie breaker.

Sorting preserves the rows and yields the same key sequence for any
permutation of those rows. Pages at successive offsets partition that order,
including pages past the end. Dropping the final ID makes two distinct tied
rows compare equal. Inserting a newer row between reads can repeat the first
row on the second page even with the correct order.

## Post-entry witnessed player events

[WitnessOrder.lean](./WitnessOrder.lean) models the
[stored-order projection](https://github.com/Wisdoverse/novelworld/blob/3eb396e2da4957dab12fcc2e9d30c92e15155f4d/services/narrative-service/src/domain/entities/narrative_node.rs#L783-L816).
The filter identifies eligible rows. Reversing, taking four and reversing
again selects their last four in stored order, with ties intact.
[Context fitting](https://github.com/Wisdoverse/novelworld/blob/3eb396e2da4957dab12fcc2e9d30c92e15155f4d/services/narrative-service/src/domain/entities/narrative_node.rs#L1007-L1043)
can then drop leading events. The proof takes eligibility and the number
of fit removals as inputs. Nondecreasing turn numbers are preserved when
the input has that order. The
[turn writer](https://github.com/Wisdoverse/novelworld/blob/3eb396e2da4957dab12fcc2e9d30c92e15155f4d/services/narrative-service/src/domain/entities/narrative_node.rs#L695-L707)
appends each turn's events. A synthetic input with turns `[11, 3, 7]`
kept that order through the
[Agent validator](https://github.com/Wisdoverse/novelworld/blob/3eb396e2da4957dab12fcc2e9d30c92e15155f4d/services/agent-service/src/infrastructure/http/narrative_client.rs#L263-L273)
and the
[prompt projection](https://github.com/Wisdoverse/novelworld/blob/3eb396e2da4957dab12fcc2e9d30c92e15155f4d/services/agent-service/src/application/handlers/mod.rs#L787-L797).

The [#1169 study](https://github.com/Wisdoverse/novelworld/issues/1169)
matched 27 paired Narrative outcomes and checked 20 Agent prompts from
their shared output. The registered run rejected the optimization for two
reasons. The driver passed process index 9 as the offset instead of reducing
it modulo nine. The range check stopped the tenth timing process before
sampling. The allocation no-increase rule also failed in all four replicates.
Live bytes before drop rose from 787 to 1,123 for `single` and from 768 to
1,152 for `late-witness-many-actors`. The existing implementation stays in
place and the incomplete timings establish no performance result.

```bash
cargo test --locked -p narrative-service --lib domain::entities::world_session::tests::public_world_context_keeps_only_the_characters_latest_witnessed_events -- --exact
```

## Visibility at each read

[HistoryVisibility.lean](./HistoryVisibility.lean) models the chat repository's
join and read limits. The message must match the requested character, reader
account, and novel. The joined turn must be completed. The message chapter
must equal the turn chapter, and a present persona marker must satisfy
`1 ≤ marker ≤ turn chapter ≤ progress`. A self reader needs a stored self turn
with no reader character ID. A character reader needs that exact stored
character ID and character identity type. Missing markers on historical rows
are not current provenance.

The [paginated query's original guards](https://github.com/Wisdoverse/novelworld/blob/96c680d0266740bd99494a847a29bf2a68f5f283/services/agent-service/src/infrastructure/persistence/pg_chat_repo.rs#L578-L642)
are the input to `bounded_history_matches_original`. Paginated history
now coalesces the inclusive persona-to-turn bound to false on a missing
marker. Message-to-turn chapter equality and the message progress ceiling
imply the former turn and persona progress bounds. A marker at chapter five
for a chapter-four turn still fails at progress five. The proof compares
visible rows for all reader and legacy-access inputs. The existing ordering
model then applies to those same rows.

The paginated read also checks that the legacy client sees only a turn with a
matching plain input fingerprint. The model takes that SQL subquery's result
as an input. `find_recent` and `count` apply the joined guard without that
legacy-client filter. [The Agent handler](../../services/agent-service/src/application/handlers/mod.rs)
first resolves an owned character and validates the server reading context.
It checks the client's chapter and character ID when supplied and checks the
whole persisted reading context again after the query. A rewind withholds
the fetched history even if old rows were eligible. Chapter-chat sends require
an anchored excerpt, a self identity, and a matching guarded client view.

For an acquired claim, the first failed guard determines its rejection
and failure reason. A missed write returns turn conflict. A write error
returns unavailable. The model takes guard outcomes as inputs, and the
offline probe uses scripted dependencies.
[Stock acquired-claim path](https://github.com/Wisdoverse/novelworld/blob/2eeafa25f1ffb971e22a088f95f863eda33a1cb6/services/agent-service/src/application/handlers/mod.rs#L923-L1002)
and [#1198](https://github.com/Wisdoverse/novelworld/issues/1198).

`find_by_layer` and `search_similar` in the memory repository check scope,
chapter, and the marker's reader-progress bound for derived layers. The
separate `chat_has_safe_persona_provenance` and `derived_memory_is_visible`
checks in [MemoryManager](../../services/agent-service/src/domain/services/memory_manager.rs)
also bind the marker to the row's chapter and require a positive chapter.
Character mode omits unscoped derived prompt memory. For an arbitrary adapter
row at chapter 2 with marker 3, the query predicate accepts at progress 4 and
the prompt filter rejects. The storage constraint from
[0024](../../infra/postgres/migrations/0024_persona_provenance.sql) also rejects
that row. The models do not cover the separate persona and prompt budget checks.

`recent_character_branch_context` in [Narrative](../../services/narrative-service/src/application/handlers/mod.rs)
filters committed choices by account, novel, chapter, and explicit witnessing.
It orders visible events by chapter, choice ID, and source event index, keeps
the last four, and derives the source high-water from the last event.
[Agent's Narrative client](../../services/agent-service/src/infrastructure/http/narrative_client.rs)
validates the envelope scope and the nonempty list of up to four ordered
chapters, exact sole actor, and bounded summary. `validate_identity_context`
and `add_branch_context` in the Agent handler gate projection to self and
withhold the entire branch after a rewind below its mark. The proof treats
successful summary text checks and envelope scope validation as inputs and
models the eligibility and projection guards. Only chapter and summary reach
the prompt.

## Permanent memory replay

[HistoryReplay.lean](./HistoryReplay.lean) follows `authenticate_committed_world_turn`
and `save_permanent_memory` in [MemoryManager](../../services/agent-service/src/domain/services/memory_manager.rs),
with the memory repository's `insert_if_absent` and `find_by_id`. It takes the
authenticated parser's canonical bytes or failure as input and models the
positive chapter and fixed importance checks explicitly. It assumes lookup
by the proposed ID and successful repository I/O. It distinguishes insertion,
collision with a row, and collision without a row.
A conflict can replay only for an existing permanent row whose character,
reader, novel, chapter, importance, and exact stored bytes match. Equivalent
incoming presentations can yield the same canonical bytes. The retry never
canonicalizes the existing stored bytes. Creation time, embedding, and
persona metadata are outside the comparison. A missing row fails even after
a conflict, and malformed bytes cannot match a valid canonical payload.

## Witnessed actor projection

[WitnessActors.lean](./WitnessActors.lean) compares the full actor decode
at `17913b14f75c299566fb1937eec120bcf3a1ec3a` with the bounded actor pass
in `parse_world_history_item`. The inputs are decoded UUIDs or failures. The pass returns the viewer
first and retains up to three other IDs in source order, including
duplicates. It rejects a malformed ID at any position, even after
the retained list is full.
[Narrative world state](../../services/narrative-service/src/domain/entities/narrative_node.rs)

The registered local comparison measured median paired thread CPU ratios
of 0.662 for `sparse4-behind1024` and 0.665 for `unseen1024`. Both won
24 of 24 pairs and reduced allocation requests and requested bytes.
The trial measures context projection from preloaded state.
[#1175](https://github.com/Wisdoverse/novelworld/issues/1175)

## Required stored values

[HistoryShapes.lean](./HistoryShapes.lean) covers the state and projection
predicates from [0038](../../infra/postgres/migrations/0038_world_turn_completion_check.sql)
and [0039](../../infra/postgres/migrations/0039_required_choice_and_template_values.sql).
[0012](../../infra/postgres/migrations/0012_narrative_transitions.sql) reinstalls
the strict choice checks on migration replay. The choice model assumes 0012's
non-NULL transition and consequence columns. SQL `NULL` and absent keys are
modeled as missing at their respective boundaries. JSON null is a present
value of the wrong kind. PostgreSQL `CHECK` accepts `UNKNOWN`; the completed
turn and ready template branches explicitly require non-NULL object values,
and choices require each listed key and its expected kind. The separate
choice projection requires a non-NULL rendered narrative matching the
consequence. Omitting that guard allows `UNKNOWN` for missing text when the
projection check is isolated. The full choice shape would still reject the
missing key. The migration preflights reject `IS NOT TRUE`. Objects and
arrays are checked for kind here. Their contents can still fail domain
validation.

## Local chat attempt ownership

This model follows the #961 browser change based on `30ee41d120b8f935d560b2c01e47ad21c703bcc8`.
[HistoryChatAttempt.lean](./HistoryChatAttempt.lean) models the five state writes
in [`startTurn`](../../frontend/src/features/character-chat/model/useChatStore.ts).
A logical turn keeps its key and request body across retries under
[SPEC §6.5](../../SPEC.md#65-streaming-response). Each accepted send and explicit
retry installs a fresh object in the session's active slot. The model uses a
distinct natural number for each object identity and assumes the store retains
that reference until the attempt ends. Transport retries keep their captured
attempt. Explicit UI cancellation still checks the expected logical ID. The
model starts with one session's state. Transport parsing, view scope, and
durable server writes have separate checks.

`stale_history_is_inert` covers any finite sequence of callbacks from superseded
attempts. `wrong_turn_completion_is_inert` covers acknowledgements with a
mismatched logical key. In the old guard, a delayed delta from a cancelled
attempt could pass the same-key comparison after an explicit retry and produce
`old new`. The current state keeps `new`. A delayed transport retry also cannot
clear text from the current attempt.

The [store tests](../../frontend/src/features/character-chat/model/useChatStore.test.ts)
keep the original retry and isolation selectors. They cover stale delta, retry,
completion, and error callbacks after a cancellation or failure, with self and
adopted identities and a parallel session. They also check late installation of
a cancellation handle and the completion key. Run from `frontend`.

```bash
pnpm test src/features/character-chat/model/useChatStore.test.ts src/widgets/chat-panel/ui/ChatPanel.test.tsx
pnpm test src/features/character-chat/model/useChatStore.test.ts -t 'ignores a cancelled attempt that delivers text after a same-key retry'
```

## Executable source checks

Use disposable migrated PostgreSQL as described in
[Contributing](../../CONTRIBUTING.md#frontend) for the integration commands.
These source tests complement the kernel checks.

```bash
cargo test --locked -p integration-tests --test repository_contracts chat_history_is_scoped_by_the_committed_reader_identity -- --exact
cargo test --locked -p integration-tests --test repository_contracts postgres_memory_layer_pages_partition_the_visible_order -- --exact
cargo test --locked -p integration-tests --test repository_contracts postgres_chat_and_memory_provenance_is_noninterfering -- --exact
cargo test --locked -p agent-service --lib chapter_chat_uses_literal_source_and_proven_recent_history_only
cargo test --locked -p agent-service --lib prompt_rechecks_derived_memory_provenance_after_the_adapter
cargo test --locked -p agent-service --lib mismatched_client_view_stops_sends_and_history_before_turn_or_provider_work
cargo test --locked -p narrative-service --lib branch_context_matches_labeled_histories_across_scope_progress_and_ties
cargo test --locked -p agent-service --lib branch_context_is_non_empty_bounded_ordered_and_character_witnessed
cargo test --locked -p agent-service --lib completed_replay_requires_the_exact_permanent_scope_and_payload
cargo test --locked -p integration-tests --test legacy_migration world_turn_completion::completed_world_turns_require_object_transition_and_result -- --exact
cargo test --locked -p integration-tests --test legacy_migration required_choice_and_template_values::choices_and_ready_templates_require_every_value -- --exact
```

The proofs do not establish PostgreSQL execution plans or snapshot isolation,
server identity, transport, JSON parsing, UUID derivation, or live behavior.
