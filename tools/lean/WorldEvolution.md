# World evolution and reader handoff

The models follow NovelWorld source at `e689a5bc15bee0dc1c3d754ab72c00f590328901`.
Run `bash tools/lean/check.sh` from the repository root with the pinned Lean
toolchain. The files are standalone and import the bundled `Init` module.
[The source progression ADR](../../docs/adr/0013-same-world-source-progression.md)
and [the advanced rules ADR](../../docs/adr/0010-versioned-basic-game-rules.md)
own the surrounding contracts.

## Source catalog and chronology

[WorldEvolutionSource.lean](WorldEvolutionSource.lean) preserves every old
definition in its original order, then appends exactly the definitions with
new IDs in incoming order. Candidate lists and resulting catalogs are each
limited to 256 items. Each new definition needs nonempty, strictly increasing citations in the allowed
range, with a maximum of 256 citations. An event or goal also needs its
intrinsic citations included in that complete authority. Duplicate IDs
are rejected even if the same ID was already admitted. An older definition
keeps its existing content, regardless of new text or citations for its ID.
[The domain append and source extension](../../services/narrative-service/src/domain/entities/world_source.rs#L88-L294)
apply the same append to each catalog and validate on a local snapshot
before writing state.
[The `append` function at 70cc8d8d](https://github.com/Wisdoverse/novelworld/blob/70cc8d8d69a06e9c71f4251f381a1b38b0192ff5/services/narrative-service/src/domain/entities/world_source.rs#L95-L133)
was checked against the existing append proof. The focused order test
exercises all 24 permutations and checks rejection without mutation.

A newly admitted event must follow the maximum sequence of visited events.
The visited predicate uses an advancement timestamp or a status other
than Scheduled. An Occurred event at sequence 7 whose legacy timestamp
is absent still rejects a new event at sequence 6. Sorting preserves the
order of existing events and places each new event after every visited
one. The decision model preserves source revision, turn and catalog state
when an update is rejected, including when chronology fails after a valid
catalog append. Each successful admission advances the source by one.

The model assumes decoded values, stable identities, ordered and validated
previous events, representable Rust integers, and valid context fields
outside the modeled catalog and event projection. Ordinary catalog fields
use the same generic append law. The composed state shows one such list plus
events. The transaction, source authority read, blocked pending slot, and
JSON representation remain outside the proof.

```bash
cargo test --locked -p narrative-service --lib domain::entities::world_source::tests
cargo test --locked -p narrative-service --lib source_admission_keeps_prior_locations_and_appends_new_locations_in_delta_order
```

The [source admission suite](../../services/narrative-service/src/domain/entities/world_source.rs#L373-L729)
checks append order, changed citations for known IDs, and legacy chronology.

## Bounded character selection

[WorldActors.lean](./WorldActors.lean) checks that appending eligible,
previously unselected candidates preserves the selection bound, uniqueness,
and eligibility over an arbitrary ordered list. The four-slot witness
excludes the fifth living candidate. The model supplies the candidate
order and eligibility. It does not derive goal rotation, source evidence,
or the successful-turn validation rules.

Checked against `6083bc70b58dc56009f262a910fa3127bb7eba5e` for
[`active_character_agents`](https://github.com/Wisdoverse/novelworld/blob/6083bc70b58dc56009f262a910fa3127bb7eba5e/services/narrative-service/src/domain/entities/world_session.rs#L1488).
The executable test checks explicit ordered prompt and event IDs for
direct and goal targets, dead and overlapping candidates, and rotating
goal fill. A fifth living actor is rejected by the parser, and stored
transition validation rejects both an extra and a missing actor without
changing the world.

```bash
cargo test --locked -p narrative-service --lib bounded_actor_selection_controls_prompt_and_stored_events
```

## World turn prompt history

[#1157](https://github.com/Wisdoverse/novelworld/issues/1157) changes the
[prompt builder](../../services/narrative-service/src/domain/entities/world_session.rs#L708)
from the full clone at `c23c7742970ac1763860828c37cc91f7ae68947f` to a bounded
history copy.
Review the [checkpoint validator](../../services/narrative-service/src/domain/entities/world_session.rs#L1251) with the projection.
The handler applies the existing byte and character budgets to the complete prompt.

[WorldTurn.lean](./WorldTurn.lean) equates the ordered slice with dropping the
old prefix. It gives the exact index offset and `min(length, 8)` retained length.
The model assumes finite ordered choice and event arrays with per-record errors
supplied by the Rust validator. It returns the first choice error ahead of any
event error, including errors in records outside the retained suffix. Object and
array shape checks, JSON field scrubbing, serialization, and allocation counts
have separate executable evidence.

```bash
lean -j1 -DwarningAsError=true tools/lean/WorldTurn.lean
cargo test --locked -p narrative-service --lib domain::entities::world_session::tests::world_turn_prompt_bounds_history_without_mutating_authoritative_state -- --exact
cargo test --locked -p narrative-service --lib domain::entities::world_session::tests::maximum_legal_choice_history_stays_inside_the_world_turn_prompt_budget -- --exact
```

## Frozen D20 checks and movement

[WorldEvolutionCheck.lean](WorldEvolutionCheck.lean) uses integer Euclidean
division by two for the score modifier. At an odd score below ten it rounds
down. A dice total equal to the DC succeeds. A pending adjudication can
settle once with the same binding, score, roll, total and template DC.
Easy and hard decisions adjust the base and clamp the resulting DC.
Impossible and automatic success ignore the dice total for their outcome.
Template fallback keeps adjudication metadata. It has the same DC and
success calculation as a check without adjudication, while replay compares
the complete stored check and rejects substituting one for the other.
Settlement can produce template fallback from pending and always retains
a resolved adjudication. See
[`ActionCheck`, settlement and resolution](../../services/narrative-service/src/domain/entities/game_rules.rs#L378-L576)
and [the completion equality check](../../services/narrative-service/src/infrastructure/persistence/pg_world_turn_repo.rs#L476-L551).

[WorldEvolutionRead.lean](WorldEvolutionRead.lean) follows [the chapter resolver at 00364e54](https://github.com/Wisdoverse/novelworld/blob/00364e54eaaf14c91c7343afb99e2a884caa5edf/services/narrative-service/src/application/handlers/mod.rs#L3031-L3080).
An eligible stored choice or continuation takes precedence. An extended world
with an absent projection returns canon, independently of earlier reads.
The model assumes an owned and visible canonical chapter, scoped projections,
and a permitted reader identity. It ends at delegation to legacy recovery.
The Narrative handler tests exercise admission and replay with fixture ports.
A separate rewind case reaches the continuation provider stub before the
progress recheck. The D20 fixture checks effective targets in both investigation
catalogs and declines ambiguous matches. It preserves the entry context and
the rule template.

The comparison base `fdb5cd08c723cc755111680e5ff708167b5bd55f` cloned the choices
array when building the restricted view.
[#1162](https://github.com/Wisdoverse/novelworld/issues/1162) moves the original
array into a new object with empty `world_events`.
[`narrative_world_state`](../../services/narrative-service/src/application/handlers/mod.rs#L942)
checks the full ceiling for self and the validated choice ceiling for other
identities. Both internal callers receive the original snapshot.

`RestrictedChoiceView` in [WorldEvolutionReplay.lean](WorldEvolutionReplay.lean)
models the first error, progress observation, and exact restricted fields.
The model assumes supplied choice validation and reader observations.
An absent ceiling skips the chapter read. A later identity observation
cannot restore a removed field. Rust tests check reuse of the owned array
and hidden-state exclusion.

```bash
cargo test --locked -p narrative-service --lib choices_only_world_state_reuses_the_owned_choice_array
cargo test --locked -p narrative-service --lib character_choice_recovery_ignores_hidden_open_world_high_water_and_switching_back_resumes
```

The [transition parser](../../services/narrative-service/src/domain/entities/world_session.rs#L523-L619)
clears every proposed player effect and canonical override after a failed
check. A failed targeted action can commit an empty mutation with the
existing player location. World time and independently admitted events
can still advance. Successful Ally, Oppose and thread actions require
the relevant target effect. A successful Travel admits only the requested
valid destination. The same destination rule applies to narrative mode
without a check. A non-Travel proposal loses its destination before
validation, and a stored non-Travel destination is invalid on replay.
[The transition validator](../../services/narrative-service/src/domain/entities/world_session.rs#L873-L1161)
checks stored effects and bindings.

The model starts after decoding and abstracts the template version,
canon, attribute and series binding as an immutable identity. It assumes
the named target and other transition fields have passed their independent
validation. It projects the mutation fields and player location.
Source-backed replacement events, random rolls and generated prose remain
outside the model.

```bash
cargo test --locked -p narrative-service --lib domain::entities::game_rules::tests::resolves_a_bounded_d20_check -- --exact
cargo test --locked -p narrative-service --lib domain::entities::game_rules::tests::adjudication_maps_only_bounded_code_owned_results_without_rerolling -- --exact
cargo test --locked -p narrative-service --lib domain::entities::world_session::tests::failed_targeted_histories_ignore_proposals_and_replay_frozen_checks -- --exact
cargo test --locked -p narrative-service --lib domain::entities::world_session::tests::only_successful_travel_commits_the_requested_destination -- --exact
```

## Reducer, journal and ordinary choices

[WorldEvolutionReplay.lean](WorldEvolutionReplay.lean) follows the projected
[`apply_world_turn_with_check`](../../services/narrative-service/src/domain/entities/narrative_node.rs).
An inventory removal may fail after removing an earlier item in its working
copy. The rejected update preserves the entire recorded checkpoint and
journal. Completing advances that reader's turn and world clock once.
A failed dice check can be recorded as a successful reducer application
with an already validated empty player mutation. The model accepts a
transition only for the matching turn, effective source and frozen check.
Legacy missing source is allowed only without an admitted source context.
A supplied chapter must equal the effective chapter in either schema.

Replay of the full completed trace from a checkpoint produces the same
projected world as the original serial run. The fold uses each stored
transition and retains its exact frozen check record, with no new generation
or roll. The repository's [journal query](../../services/narrative-service/src/infrastructure/persistence/pg_world_turn_repo.rs#L668-L696)
returns the latest bounded page of completed turns in ascending order.
Replay needs the full segment after its checkpoint. The model covers one
source segment, and source admission requires a new checkpoint or the
exact corresponding admission event. In arbitrary interleavings, a
reader observes only the operations scoped to that user and novel.
[A status read](../../services/narrative-service/src/infrastructure/persistence/pg_world_turn_repo.rs#L167-L218)
looks up the scoped key, returns only status, relevant projection state and
the source high-water, and leaves both world and status stores unchanged.
The API checks ownership and saved progress before the read and rechecks
that progress against the returned high-water.
[The status handler](../../services/narrative-service/src/application/handlers/mod.rs#L1411-L1439)
owns those reads.

The reducer assumes validated application transitions, a valid owned
checkpoint, representable counters, and serialized successful writes
under the existing transaction contract. Inventory, location, event payloads
and clocks are modeled. JSON field validation, chronology outside the chosen
source segment, concurrent locks and I/O results remain implementation evidence.

[#1159](https://github.com/Wisdoverse/novelworld/issues/1159) replaces the full
state copy in `apply_world_turn_with_check` at `1a4511025ae8c5ba11826ccb2b0022098221820a`.
The commit-section model checks the root, serialized player, serialized session,
event array, location object, and thread object errors in that order. The five
write keys are distinct. Missing sections default to empty only on success.
Existing null or wrong-shaped values fail as malformed.

`same_world_and_result` compares the original staged edits with ordered
preflight. It preserves the first error or the same committed fields and
untouched data for the same success-clock sample. `failure_preserves_world`
preserves the original state and timestamp on any returned error. The model
takes earlier validation, serialization results, and ordered appends and
upserts as inputs. JSON serialization, clock scheduling, allocation, and
PostgreSQL transactions remain outside this model.

```bash
cargo test --locked -p narrative-service --lib domain::entities::narrative_node::causality_tests::world_turn_preflights_sections_before_writing -- --exact
```

`submit_choice` calls the model at most three times for one ordinary
consequence. Only a parse or contract rejection in the bounded reply
permits another logical call. Provider failures, oversized replies and
an invalid final rendered consequence stop. The projected retry loop
uses one fixed request context. Later authority checks at final commit
are outside this loop. Exact replay of an already committed choice is
outside the new generation loop.
[The choice handler](../../services/narrative-service/src/application/handlers/mod.rs#L2750-L2956)
and [its rejection-history test](../../services/narrative-service/src/toctou_tests.rs#L3142)
exercise the distinction.

```bash
cargo test --locked -p narrative-service --lib domain::entities::world_session::tests::generated_turn_histories_preserve_atomicity_clocks_and_frozen_replay -- --exact
cargo test --locked -p narrative-service --lib toctou_tests::ordinary_choice_retries_only_rejected_transitions -- --exact
cargo test --locked -p integration-tests --test repository_contracts world_turn_confirmation_reads_projection_states_without_returning_content -- --exact
cargo test --locked -p integration-tests --test repository_contracts world_turn_persists_and_exactly_replays_the_server_action_check -- --exact
cargo test --locked -p integration-tests --test repository_contracts world_turn_adjudication_cas_freezes_exact_resolution_before_commit_and_replay -- --exact
```

The repository contracts use the disposable PostgreSQL setup in
[CONTRIBUTING](../../CONTRIBUTING.md#backend).

### Relationship score bounds

[RelationshipScore.lean](RelationshipScore.lean) models the two JSON
writers and the direct getter in
[Narrative's world state](../../services/narrative-service/src/domain/entities/narrative_node.rs)
for [#1168](https://github.com/Wisdoverse/novelworld/issues/1168). The
reviewed baseline is `3eb396e2da4957dab12fcc2e9d30c92e15155f4d`.
The model takes the existing signed JSON decode result and defaults to
50 when it is absent. Both writers widen their signed delta, saturate the
sum to the signed 64-bit range, clamp to 0 through 100 and then narrow.
The getter uses delta zero. The proof shows equality with the clamp of
the mathematical integer sum for all inputs and establishes the range
before narrowing.

The model assumes Rust's signed representation, saturating addition and
lossless narrowing on the proven range. It abstracts the existing JSON
decode, player validation, relationship map selection and error order.
The typed world-turn path stays separate. The early-clamp witness would
turn 105 followed by −10 into 90 instead of 95. The premature narrowing
witness would turn the largest signed 64-bit value into −1 before the
getter clamps it.

```sh
lean -j1 -DwarningAsError=true tools/lean/RelationshipScore.lean
cargo test --locked -p narrative-service --lib domain::entities::narrative_node::causality_tests::relationship_scores_match_the_wide_sum -- --exact
```

## Reader confirmation and admitted scene

[WorldEvolutionHandoff.lean](WorldEvolutionHandoff.lean) separates the
read-only confirmation effect from the original write path. The receipt
must match the pending key, expected turn, previous source and target source.
Only then may its hint be recorded. The next read must return the scoped
player and world at or above the observed source and turn. Saved progress
must have the same scope and a valid chapter. The effect then cancels the
exact progress, world and world-state reads before replacing any cache.
[The confirmation hook](../../frontend/src/features/world-source/model/useWorldSourceProgression.ts)
and [the world scope check](../../frontend/src/entities/narrative/api.ts#L104-L112)
own these predicates.

[WorldBusyRecovery.lean](WorldBusyRecovery.lean) covers the separate Busy
refresh in [the source hook at the original revision](https://github.com/Wisdoverse/novelworld/blob/24af93e9218d60f02048f329fe857c78567bc2e9/frontend/src/features/world-source/model/useWorldSourceProgression.ts#L274-L296).
The model assumes cancellation prevents an already-started query from
publishing after it settles. A same-revision read can add a recoverable
turn. An older response cannot replace a newer scoped cache, and a failed
refresh leaves the bootstrap read eligible to finish. The real QueryClient
tests cover both response orders and both turn representations. The
automatic admission law uses the committed turn's source, or its entry
source fallback, so the turn stays ineligible after source expansion even
without a local lock.

```sh
lean -j1 -DwarningAsError=true tools/lean/WorldBusyRecovery.lean
pnpm --dir frontend test src/features/world-source/model/useWorldSourceProgression.test.tsx -t 'preserves Busy recovery|only admits a new'
```

After each receipt, world, progress and cancellation wait, the reader must
still be mounted, self, un-aborted and on the same user, novel, route and
operation key. The retry sleep observes the same currentness and fixed
deadline. The model assumes retry classification already selected the
delay. A replacement after cancellation cannot publish the old flight's
view or navigate. A current rewind can publish the saved progress alone
with the key retained. A newer cached progress, world revision, or source
can block replacement. Successful confirmation navigates to the maximum
of the admitted chapter, the effective world source and saved progress.

`ReaderPage` selects an admitted scene only for a matching Player and
world, a terminal latest turn, no unresolved turn or projection, and a
route at the adjacent admitted source. The dashboard uses the new scene as
the latest panel with the Player's recorded location. The existing turn
remains the preceding narrative. This branch is separate from optional
chapter-opening content and focus. See
[the reader selection](../../frontend/src/pages/reader/ui/ReaderPage.tsx#L227-L276)
and [the dashboard panels](../../frontend/src/widgets/world-dashboard/ui/WorldDashboard.tsx#L270-L302).

The model assumes validated storage entries, an already started
confirmation effect, safe decoded chapter and turn integers, and timestamps
that preserve the source comparison order. Asynchronous handoffs are
sampled at the same guards as the hook. The proof does not cover React
scheduling, HTTP delivery or the original progress and admission writes.

Run from `frontend`.

```bash
pnpm test src/features/world-source/model/useWorldSourceProgression.test.tsx
pnpm exec playwright test e2e/world-source-progression.spec.ts -g 'admitted scene keeps the recorded location'
```

The [receipt schedule matrix](../../frontend/src/features/world-source/model/useWorldSourceProgression.test.tsx)
crosses four waits with changes of route, identity, user, book and operation.
The [browser scenarios](../../frontend/e2e/world-source-progression.spec.ts)
also check the recorded location and preceding narrative without an opening.

## Open-world draft locale

[WorldDraftLocale.lean](WorldDraftLocale.lean) follows the
[scene fingerprint and localized suggestions](https://github.com/Wisdoverse/novelworld/blob/3942a970180adb4b75faa85456f682ea75285710/frontend/src/features/world-action/ui/WorldActionForm.tsx#L72-L141)
and the [scene-change effect](https://github.com/Wisdoverse/novelworld/blob/3942a970180adb4b75faa85456f682ea75285710/frontend/src/features/world-action/ui/WorldActionForm.tsx#L147-L170).
`locale_history_preserves_draft_and_eligibility` checks any finite sequence
of locale changes. `locale_history_cannot_confirm` keeps a pending draft
blocked until a separate confirmation. Adding a locale bit to scene identity
makes an edited draft require confirmation even when every scene fact is the
same. The model assumes a stable fingerprint for equivalent views, stable
target identifiers and suggestion keys, and an already computed nonblank
text check. React delivery and rendering use separate frontend evidence.

The form tests use the shared language selector across two locales, single
switches and round trips, three choices and edited or untouched drafts.
They also check an equivalent refetch and retain the real scene-change
confirmation case. The ReaderPage tests locate the actual selector in its
header and fallback shells while using mocked query and widget fixtures.

```bash
pnpm test src/features/world-action/ui/WorldActionForm.test.tsx src/pages/reader/ui/ReaderPage.test.tsx
```

## Proof controls

Check faults on disposable copies with the pinned Lean command. Run the
concrete changed behavior separately from the original proof.

| Changed model behavior | Original theorem |
| --- | --- |
| Accept duplicates of an already admitted identity | `duplicate_candidate_rejected` |
| Treat only an event timestamp as evidence of a visit | `legacy_outcome_counts_as_visited` |
| Change the source on a rejected extension | `rejected_delta_is_atomic` |
| Fail a dice tie at the DC | `equality_at_dc_succeeds` |
| Let settling pending erase adjudication metadata | `settlement_retains_resolved_adjudication` |
| Replay template fallback as a check without adjudication | `fallback_cannot_replay_as_unadjudicated_template` |
| Let successful Travel use a different model-proposed place | `successful_travel_uses_exact_destination` |
| Write one reader's accepted completion to another reader | `histories_observe_only_their_own_scope` |
| Retry a provider failure while generating a choice consequence | `choice_stops_on_terminal_outcome` |
| Accept a receipt with wrong source coordinates | `wrong_receipt_stops_before_writing_hint` |
| Skip the post-cancellation reader guard | `final_navigation_requires_current_progress` |
| Include the language in scene identity | `locale_history_preserves_draft_and_eligibility` |

Compare the linked owners against the sync revision when changing a
modeled decision. The Lean results establish the stated projections.
The existing source, repository and browser tests cover their concrete
implementation boundaries.

[Whole-event source authority](./WorldAuthority.md) covers the earlier Novel
projection that supplies source definitions and events to this admission step.

## Series source draft prefill

[WorldDraftLocale.lean](./WorldDraftLocale.lean) also models
[`fillSourceBackground`](../../frontend/src/features/novel-world-series/ui/WorldSeriesDialog.tsx)
at `78e55dca3e674431849724c21dbc1979c17e6846`. The two laws describe a
response in the same mounted dialog. The scope flag represents the current
principal and create mode. The source must still match the request, and the
current text must equal the text captured at dispatch. Editing and then
restoring the original text satisfies that equality. The model tracks
current text and selection values, with no edit history.

From `frontend`, run
`pnpm test src/features/novel-world-series/ui/WorldSeriesDialog.test.tsx`.
The held-response test varies source and text independently and verifies
that an eligible response fills the field without creating or confirming
a series. The model does not cover navigation, authentication, or storage.

## World session validation transfers

[SessionTransfers.lean](./SessionTransfers.lean) models the two validation
changes in [#1141](https://github.com/Wisdoverse/novelworld/issues/1141)
against `17913b14f75c299566fb1937eec120bcf3a1ec3a`. The selected context
has already passed version-specific validation and any sealed origin checks.
Equal event counts and ordered full event equality transfer unique IDs to
the session. The session clock check still applies. A zipped comparison
alone can accept a truncated event list.

Equal death lists transfer uniqueness and unlocked-cast membership.
Unequal lists follow the original check order. A reordered or extended
list can pass. An empty session list fails when the context records
deaths. Equal length alone cannot establish membership. The model
preserves the first error at this cut and passes through the perception
outcome. It assumes prior context validation and starts after origin
selection.

The Rust test checks v1 and v2 origins, source extension, and empty and
full casts. It checks full validation results, first errors, and input
preservation across event, timestamp, and death-list cases.

The registered local comparison retained 384 CPU pairs and 128
allocation records. No workload met the CPU veto. Allocation requests
and requested bytes fell for singleton, legacy, typical, and 256-record
sessions on both measured paths. No allocation counter increased.
The study covers local validation and source high-water reading.

```bash
lean -j1 -DwarningAsError=true tools/lean/SessionTransfers.lean
cargo test --locked -p narrative-service --lib transferred_session_checks_preserve_first_error_and_input
```
