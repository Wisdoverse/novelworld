# Budget and dispatch models

The models track NovelWorld source at `daa0addb43b6a7677f75e20d748ee8d187e41def`.
From the repository root, run `bash tools/lean/check.sh` with the pinned
toolchain in `tools/lean/lean-toolchain`. Each file is standalone and imports
Lean's standard `Init` module. See the [Diagnostic budget ADR](../../docs/adr/0004-durable-diagnostic-budget.md)
for release and funding policy.

## Diagnostic receipt ledger

[BudgetLedger.lean](BudgetLedger.lean) reads charges from the receipt list.
An unsettled receipt contributes its full quote. A settled receipt contributes
one attempt and the actual token and micro-CNY totals. For fixed nonnegative
rates, restricting input and output to their reserved ceilings makes both the
sum of tokens and the sum of their priced products monotone. The cached-input
count is validated and retained for equality. It does not discount the charge.

`replacement_accounting` proves that replacing a receipt has the same
charge effect as subtracting the old contribution and adding the new one.
`settle_exact_refund` establishes the attempt count and the two exact refund
amounts. Equal settlement replay is a no-op, and conflicting evidence is
rejected. Induction from the empty ledger gives the conserved attempt count
and all three limits for arbitrary finite serialized histories. See
[`Profile::quote` and `Profile::usage`](../../services/user-service/src/domain/entities/diagnostic_budget.rs#L287-L365)
and the [PostgreSQL adapter's reserve, settle and seal methods](../../services/user-service/src/infrastructure/persistence/pg_diagnostic_budget.rs#L256-L379).

[Local experiment #1110](https://github.com/Wisdoverse/novelworld/issues/1110)
retained the original reservation path. The candidate passed the decision and
statement-count checks across 640 measured batches in eight pairs. It reduced
fresh reservations from eight SQL statements to seven, while duplicates kept
five. The duplicate control triggered the preregistered veto. Pooled elapsed
p95 rose from 8.740 to 20.203 ms, and paired candidate-to-stock p95 ratios had
order medians of 1.360 and 1.578. These shared-host observations support the
rejection without attributing the difference to the SQL change.

The model assumes a verified immutable registration, adapter-side dispatch
identity and UUID validation, a valid compiled price table, checked integer
and database conversions, and an atomic transaction per successful step.
The binding stands for the verified registration scope. Each supplied time
is the database observation after acquiring the aggregate lock. The amount
is derived from the validated receipt's operation and output limit. Corrupt
rows and transaction failures are outside the history. No proof of PostgreSQL
locking or concurrency follows. A fully free embedding has zero output and
cost, still consumes one attempt, and can settle once even after seal. A fresh
reservation at expiry fails. An existing attempt ID conflicts ahead of the
seal or expiry check.

Run the User domain quote tests with
`cargo test --locked -p user-service --lib domain::entities::diagnostic_budget::tests`.
The [receipt-history matrix](../../tests/integration/tests/diagnostic_budget.rs#L294)
compares the real PostgreSQL adapter against an independent ledger, while the
[same-receipt settlement race](../../tests/integration/tests/diagnostic_budget.rs#L501)
exercises the lock boundary with two connections. Run with the disposable
PostgreSQL setup in [CONTRIBUTING](../../CONTRIBUTING.md#backend) using
`cargo test --locked -p integration-tests --test diagnostic_budget`.

At `8550fff2`, the [adapter deadline](../../services/user-service/src/infrastructure/persistence/pg_diagnostic_budget.rs#L46-L50)
wraps the reservation before pool acquisition. The
[pool acquisition test](../../tests/integration/tests/diagnostic_budget.rs#L610)
holds the only connection and advances Tokio time from just before to just
after four seconds. It resumes the clock before querying the ledger.
The test observes no charge or receipt after releasing the connection,
then an exact first receipt for a distinct explicit attempt.

The acknowledgement model leaves the serialized ledger step unchanged.
The theorem identifies the committed grant and its exact quote, and keeps
both totals within the registered limits. A missing acknowledgement fits
both a request that never reached a ledger step and an unobserved successful
commit. A delivered acknowledgement exposes its result. The concrete witness
shows that a missing acknowledgement cannot establish exhaustion or rollback.
The model assumes atomic steps and abstracts transport timing and work after
the test's observations.

## Budgeted synchronous chat

[BudgetDispatch.lean](BudgetDispatch.lean) models loop entries after request
validation and admission for budgeted, non-series chat. Every dispatch follows
a new named grant with the same binding, the expected attempt ID, a bounded
positive ordinal, and the quoted amount. IDs are abstract fresh local symbols
per invocation. Missing, malformed, denied and unparseable acknowledgements
are absent grants. The grant test also requires time remaining at
acknowledgement. See [the control client](../../crates/llm-client/src/diagnostic_budget.rs#L526-L593)
and the [chat loop](../../crates/llm-client/src/client.rs#L163-L406).

The physical count advances once for every dispatch. An explicit valid
`max_attempts` is checked before requesting a grant. The remaining loop work
is one current call, at most three status retries, and at most one JSON-to-plain
fallback. The transition to plain preserves the same retry count and requires
an explicitly complete empty JSON response and matching settlement evidence.
The model records an accepted settlement within its dispatch before any
continuation. From the first plain dispatch onward, the mode stays plain. Successful replies also require matching usage and settlement
before completion in the Rust loop. The model records the acknowledged
settlement and stops. A failed or ambiguous result retains its grant charge
unless the ledger already committed settlement.

The [retry policy](../../crates/llm-client/src/retry.rs) admits 429 and statuses
at least 500. Default sleeps are 1, 2 and 4 seconds, and a parsed Retry-After
value is capped at 120 seconds. Model time has a fixed origin and moves forward
under all supplied latencies. A retry wakes at or after its requested delay,
even if the scheduler runs late. If that wake reaches the deadline, no next
grant can be admitted. This uses the actual post and acknowledgement checks
against the original deadline. A shorter sleep leaves an opportunity for
work if it can still obtain a timely grant and receive a response. Settlement acknowledgement is an observation of the bounded control call.
The model does not bound scheduling latency, verify Tokio or reqwest, or count upstream
billing, proxy retries or work continuing after cancellation. Control request
cancellation and the separate five-second control timeout are represented by
missing evidence.

The [shared allowance and grant sequence matrix from #821](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/crates/llm-client/src/diagnostic_transport_tests.rs#L1008-L1151)
exercises the physical count, fresh grants and settlement order. Run
`cargo test --locked -p llm-client --lib diagnostic_transport_tests::chat_grant_sequence_across_retries_and_json_fallback -- --exact`.
At the source sync revision, its cases are in
`attempt_allowance_precedes_grants_and_counts_retries_and_fallback` and
`retry_and_json_fallback_require_fresh_reservations`. The control suite
also checks the named acknowledgement failures. Run
`cargo test --locked -p llm-client --lib diagnostic_transport_tests`.
The [retry deadline test](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/crates/llm-client/src/tests.rs#L802-L913) runs
the shared loop's timeout case. Run
`cargo test --locked -p llm-client --lib tests::retry_delay_cannot_outlive_the_total_deadline -- --exact`.
A schedule with three status retries, one complete empty JSON result and
another retryable response dispatches five times. Resetting the status
counter on fallback incorrectly admits a sixth dispatch.

The reservation-attempt extension from [#1103](https://github.com/Wisdoverse/novelworld/issues/1103)
uses source sync `c06cc0924e4dd2d81bb579e6b6f2bd98cf2c45e0`. The
[chat loop](https://github.com/Wisdoverse/novelworld/blob/c06cc0924e4dd2d81bb579e6b6f2bd98cf2c45e0/crates/llm-client/src/client.rs#L201-L238)
checks the physical cap before reaching the control client. The
[POST admission check](https://github.com/Wisdoverse/novelworld/blob/c06cc0924e4dd2d81bb579e6b6f2bd98cf2c45e0/crates/llm-client/src/diagnostic_budget.rs#L382-L409)
uses the original deadline after local preparation. The model advances from
loop entry by the supplied preparation delay before counting a reservation
attempt. A POST cutoff records no attempt. If the POST is admitted, the
model records an attempt before applying the grant validation and separate
acknowledgement deadline. The model assumes local preparation can reach the
POST admission check given time and a valid request. An admitted POST may
fail to reach the remote ledger. A missing or unusable acknowledgement may
also follow a committed remote reservation.

Under the same initial retry and physical counter assumptions as
`dispatch_limits`, `reservation_limits` bounds attempts by the remaining
retry and fallback allowance and any configured physical cap.
`reservations_match_dispatches` pairs each dispatch with an admitted attempt
and permits one extra attempt at the end if that attempt produced no usable
grant. A 429 followed by a settled empty JSON response and a lost or malformed
third grant gives two dispatches and three reservation attempts at cap three.
Cap two stops before that third POST. The local fixture observes reservation,
provider and settlement requests in order.
Run `cargo test --locked -p llm-client --lib diagnostic_transport_tests::chat_counts_an_unusable_third_reservation_only_when_admitted -- --exact`.

The status rule applies to the whole `u16` domain, including codes above
599. The delay model takes a parsed number or a fallback. Rust parses
`Retry-After` as `u64` seconds, so overflow and HTTP dates use the fallback.
The proofs bound a status retry's counter and delay and rule out continuation
on 3xx. Loopback tests check the regular client response and target delivery.
The allowance and deadline tests above check the budgeted loop separately.

```sh
cargo test --locked -p llm-client --lib tests::test_should
cargo test --locked -p llm-client --lib tests::test_retry
cargo test --locked -p llm-client --lib tests::redirects_are_not_followed_or_observed_as_target_responses -- --exact
```

## Stream usage

[BudgetStream.lean](BudgetStream.lean) starts at ordered decoded SSE frames
for Chat Completions. A usable snapshot on an ordinary frame is a report.
StepFun suppresses valid intermediate snapshots and reports usage on a
finish-reason frame or a choices-empty frame. Both paths still parse the
usage before suppression. Malformed JSON or choices, rejected finish reasons
and invalid usage are terminal parse failures. Usage on the stopping choice
alone does not close the stream. `[DONE]` closes it, and upstream exhaustion
before `[DONE]` is incomplete. See the [OpenAI-compatible parsers](../../crates/llm-client/src/providers/openai.rs#L494-L582)
and their [SSE decoder](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/crates/llm-client/src/providers/sse.rs#L24-L218).

One usage-bearing terminal frame with valid usage, preceded by valid
nonreporting frames and followed by `[DONE]`, yields exactly one report
on the cumulative path. Two valid usage-bearing terminal candidates followed
by `[DONE]` can both report, so the raw parser does not deduplicate. The
[observer](../../crates/llm-client/src/client.rs#L862-L952) stops at the second
report and requires one usage and an acknowledged settlement before budgeted
completion. The model's acknowledgement assumes the real model match, bounded
usage and named evidence checks. Stream decoder bytes, transport timeouts,
response model changes, delta text and early consumer drops remain covered by
runtime tests. The fold assumes successful framing and validation of fields
outside its usage and terminal projection.

The [all-byte-split SSE test](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/crates/llm-client/src/tests.rs#L1531-L1560) checks
the framing assumption. The [integrated stream usage test from #827](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/crates/llm-client/src/tests.rs#L1644-L1742)
checks both parser paths at every byte cut. Run
`cargo test --locked -p llm-client --lib tests::sse_decoder` and
`cargo test --locked -p llm-client --lib tests::cumulative_stream_usage_is_invariant_at_every_byte_split -- --exact`.
At the source sync revision, the matching usage case is
`stepfun_stream_reports_only_terminal_cumulative_usage`.
The [invalid stream evidence and settlement tests](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/crates/llm-client/src/diagnostic_transport_tests.rs#L1175-L1279)
cover duplicate usage, parse errors, completion and consumer drop. Run
`cargo test --locked -p llm-client --lib diagnostic_transport_tests::stream_requires_settlement_before_finished_and_never_refunds_a_drop -- --exact`.

## Concurrent Canon calls

The [Canon loopback test](../../crates/llm-client/src/diagnostic_transport_tests.rs#L251-L331)
starts four calls by polling their joined future once on a current-thread
runtime. It observes four entered calls, no completed calls, and no server
receipts before yielding. The diagnostic admission permit covers reservation,
provider work and acknowledged settlement. Under the fixture's successful
history, each next admission follows settlement of the prior grant. The
test checks pending grants, final charge and the peak against the local cap.

[#1124](https://github.com/Wisdoverse/novelworld/issues/1124) removes four
20 ms provider delays from the fixture at source sync
`3444b75c6140be1809531c3e3386413236157bcb`. This removes 80 ms of requested
timer durations from the successful path. Runtime scheduling and delivery
latency are outside that count. The queue expiry and cancellation cases
keep their existing deadlines.

[CanonAdmission.lean](CanonAdmission.lean) checks the charge arithmetic for
that successful history, assuming the prior grant has settled before a new
reservation. It gives the cap counterexample for three simultaneous quotes.

## Narrative branch repair

[BudgetBranch.lean](BudgetBranch.lean) counts logical calls to
`NarrativeLlm::chat_json` inside a single admitted branch generation. Each
successful model reply either validates or fails the branch contract,
including the source anchor check. Only contract failure can re-enter the
loop. Provider failure stops immediately. Each of at most three calls
requires source visibility, self identity, no committed or cached winner,
and branch eligibility. The first observation summarizes the pre-loop checks
for an owned key chapter and an admitted prompt. Each later observation comes from the repeated reads in the loop. A rewind,
identity switch, world entry or concurrent winner can remove the opportunity
to dispatch again after a contract rejection. Separate reads can still race,
and this scope covers dispatch admission and count. Final publication,
transport retries, and provider semantic quality are outside this model. See
[`get_branch_node_within_deadline`](../../services/narrative-service/src/application/handlers/mod.rs#L2421-L2576),
[the contract parser](../../services/narrative-service/src/domain/services/narrative_engine.rs#L42-L80),
and [the LLM adapter](../../services/narrative-service/src/infrastructure/llm/mod.rs#L31-L44).

The [branch repair history matrix from #825](../../services/narrative-service/src/toctou_tests.rs#L3399)
exercises the transition with bad contract replies, provider failures and late
authority changes. Run
`cargo test --locked -p narrative-service --lib toctou_tests::branch_generation_`.
At the source sync revision, the prefix selects the separate retry, error and
authority cases. After integration it selects the combined matrix as well
as the progress publication regression.

## Proof controls

Check faults on disposable copies with the pinned Lean command. First check
the changed behavior in a concrete example. Then check that the corresponding
original theorem fails.

| Changed model behavior | Original theorem |
| --- | --- |
| Refund the attempt on settlement | `settle_exact_refund` |
| Ignore cached-input evidence when comparing a replay | `settled_replay_and_conflict` |
| Deny a reservation whose monetary charge is zero | `reserve_records_full_quote` |
| Reset the status retry count when falling back to plain mode | `continuation_spends_allowance` |
| Bypass the physical cap, grant check or settlement check | `dispatch_limits`, `every_dispatch_has_grant`, `fallback_requires_settlement` |
| Skip the retry delay | `retry_delay_blocks_new_grant` |
| Report intermediate cumulative usage | `cumulative_prefix` |
| Report completion on a stopping choice without `[DONE]` | `final_usage_frame_is_not_completion` |
| Skip retry authorization or retry a provider failure | `rejection_rechecks_changed_authority`, `provider_failure_is_terminal` |

If the source changes, compare the linked functions and tests with the sync
revision. Update the proof and its regression witness together when a modeled
decision changes.

## Empty JSON fallback and reply evidence

At [`974fe5914a2478a370a7d912cf42926cbf60941c`](https://github.com/Wisdoverse/novelworld/tree/974fe5914a2478a370a7d912cf42926cbf60941c),
[the ordinary chat loop](https://github.com/Wisdoverse/novelworld/blob/974fe5914a2478a370a7d912cf42926cbf60941c/crates/llm-client/src/client.rs#L202-L371)
retains the successful plain reply and records the model of each attempt.
[ReplyUsage.lean](./ReplyUsage.lean) starts at two decoded replies after
one admitted fallback. Each known report contributes its input and output
counts once. Either missing report makes the single logical report incomplete.
The witness compares the combined count and both model identities against
last-reply-only reporting. Limits, malformed envelopes, retries, budgeted
settlement, provider data and telemetry transport are outside this model.

[WireReserve.lean](./WireReserve.lean) covers the object-only reserve envelope.
The loopback tests cross all seven positional mutations, 32 empty-first
fallback inputs and six length-truncated character extraction replies. They
observe request format and dispatch count locally.

```sh
cargo test --locked -p llm-client --lib positional_reserve_acknowledgements_never_dispatch
cargo test --locked -p llm-client --lib empty_json_fallback_keeps_earlier_model_and_missing_usage_visible
cargo test --locked -p llm-client --lib truncated_json_does_not_fallback_or_retry
```

Recheck the model and probes when response parsing, fallback or usage
accounting changes.

## Response-model observations

The journey collector's parsed-prefix check was added against
`704be9829455781a2814c87bb1cd28e9fa146e4f`. In
[BudgetStream.lean](BudgetStream.lean), `markerSuffix_exact` says acceptance
returns exactly the appended observations for an arbitrary ordered history.
`markerRewriteRejected` rejects a changed prefix even if it has a new tail.

The model assumes the same service and container ID and successfully parsed
markers. The [collector](../../tests/e2e/live_deepseek_journey.py) tracks
container replacement and the separate shortened-history error. The offline
`test_response_model_collection_requires_ordered_prefixes` and
`test_terminal_exact_payers_and_unresolved_drain_bound` exercise the shared
live and Diagnostic collector with command doubles. The model does not
establish Docker ordering, identity of equal markers, or what happens
between captures.
