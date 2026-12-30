# Lease renewal and local retry timing

These #886 models extend the local decision proofs from #708. Run them with
the pinned Lean 4.37.1 standard library, or through the #872 runner.

```sh
lean -j1 -DwarningAsError=true tools/lean/TimingLease.lean
lean -j1 -DwarningAsError=true tools/lean/TimingRetry.lean
```

The source baseline is
[`111575112fe19eb07c6464a0595653eabfea3593`](https://github.com/Wisdoverse/novelworld/tree/111575112fe19eb07c6464a0595653eabfea3593).
The [shared Novel guard from #867](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/services/novel-service/src/application/handlers/mod.rs#L1729-L1811)
is pinned to source blob `4da68c99e8e5c1225ac3ecd0a78905b744280c16`.
Compare these pins with the linked code whenever the interval, branch
ordering, renewal identity, retry policy, deadline placement or runtime
dependency changes. Update each affected model with its proof controls.
Revert the two models and this guide together.

## Lease renewals

The [Agent turn guard](https://github.com/Wisdoverse/novelworld/blob/111575112fe19eb07c6464a0595653eabfea3593/services/agent-service/src/application/handlers/mod.rs#L155-L224)
and [original Novel import and rule guards](https://github.com/Wisdoverse/novelworld/blob/111575112fe19eb07c6464a0595653eabfea3593/services/novel-service/src/application/handlers/mod.rs#L1665-L1825)
consume the immediate interval tick. #867 uses receiver closure for Novel stop
and one shared heartbeat with the same scheduling decisions. Time is modeled
in integral milliseconds on a monotonic clock. The initial timestamp is the
interval origin, so the first renewal is eligible after 30 seconds. We assume
the exact same ordering of timestamps in the real execution as in the trace.
If a selected tick is more than 5 ms late, Tokio's `Delay` behavior schedules
the next tick from that observation. The next tick can already be eligible
when a slow renewal returns.

A tick that starts work emits the captured turn or Novel ID and attempt. Rules
also emit the captured canon model and prompt versions. Keys and versions are
represented by equality-preserving tokens. The model assumes the repository
returns one of the recorded outcomes for those arguments. Durable fencing
depends on the exact row predicates in
[Agent renewal](https://github.com/Wisdoverse/novelworld/blob/111575112fe19eb07c6464a0595653eabfea3593/services/agent-service/src/infrastructure/persistence/pg_chat_repo.rs#L323)
and Novel
[import renewal](https://github.com/Wisdoverse/novelworld/blob/111575112fe19eb07c6464a0595653eabfea3593/services/novel-service/src/infrastructure/persistence/novel_pg_repo.rs#L374)
and [rule renewal](https://github.com/Wisdoverse/novelworld/blob/111575112fe19eb07c6464a0595653eabfea3593/services/novel-service/src/infrastructure/persistence/canon_story_model_pg_repo.rs#L376-L397).
A denied renewal or repository error ends the heartbeat. A polling operation
that is still pending when loss becomes ready can be interrupted. A later
guarded call that observes true at entry never polls its operation. The
watch wait also resolves on sender closure. If the operation and loss can
both return ready in the same selection, the operation wins after a clear
entry check. A notification alone does not establish a durable fence.

A trace can select stop while idle, ending all further renewals. When a tick
and stop are both ready, the heartbeat may select either. An already-selected
renewal can finish. No further renewal starts once the loop selects stop or
returns after a denial or error. These claims require polls to occur and give
no bound on when they occur. The examples include a late tick, a tick that
wins against a ready stop and a ready operation that wins against loss.

Integrated regression commands with #867 are:

```sh
cargo test --locked -p agent-service --lib nonstreaming_completion_keeps_its_lease_alive
cargo test --locked -p agent-service --lib lease_loss_aborts_a_blocked_commit
cargo test --locked -p novel-service --lib novel_lease_
```

The Novel filter selects `novel_lease_cadence_arguments_and_drop` and
`novel_lease_denial_and_error_interrupt_and_fence`.

## Local retry policy and deadlines

See [RetryPolicy](https://github.com/Wisdoverse/novelworld/blob/111575112fe19eb07c6464a0595653eabfea3593/crates/llm-client/src/retry.rs#L3-L23)
and the client branches for
[ordinary chat](https://github.com/Wisdoverse/novelworld/blob/111575112fe19eb07c6464a0595653eabfea3593/crates/llm-client/src/client.rs#L358-L405),
[stream setup](https://github.com/Wisdoverse/novelworld/blob/111575112fe19eb07c6464a0595653eabfea3593/crates/llm-client/src/client.rs#L414-L534)
and [embeddings](https://github.com/Wisdoverse/novelworld/blob/111575112fe19eb07c6464a0595653eabfea3593/crates/llm-client/src/client.rs#L536-L637).
`retry` starts at the status retry decision after earlier route and evidence
gates. It covers statuses 429 and at least 500 for the `u16` source domain,
with three retries beyond the initial attempt. A header parsed as Rust
`u64` seconds, including zero, is capped at 120 seconds. An absent header,
HTTP date, malformed integer or value outside `u64` falls back to 1, 2 and
4 seconds for attempts 0, 1 and 2. `delay` is used only after eligibility.
The non-HTTP fallback uses synthetic status 500 and no header. Budgeted
embeddings terminate such failures as evidence errors before retry.
Budget grants, chat fallback, physical allowances and stream body processing
are outside this local branch model.

The loop reuses its original absolute deadline. In production the default
is 300 seconds. Chat and stream setup may inherit a caller deadline. When
a repoll with an expired deadline finds the child still pending in its retry
sleep, the timeout ends the loop before another retry. A ready sleep that
resumes before the deadline can reach the next iteration, subject to the
remaining admission checks. The historical `sleepPoll` late-ready
counterexample shows that the timeout can poll the ready child before
observing expiry.

[#1108](https://github.com/Wisdoverse/novelworld/issues/1108) reproduced that
poll at source sync `e3ab5dd365c791b14fffafa12747e7e52a4eb2c4`.
The [client retry wait](../../crates/llm-client/src/client.rs) now checks the
original deadline after a ready retry sleep. For eligible ordinary
retries, an observation at or after the deadline keeps the child pending so
the enclosing timeout classifies its own error. The model takes readiness,
the observed clock, budget mode and an exhausted allowance as inputs.
`guardedSleepPoll` returns `none` for the allowance error when a ready wake
would reach an exhausted sync chat cap. This precedence applies even at an
expired wake. For stream setup and embedding the model supplies an available
physical allowance. Budgeted work with allowance keeps the previous timing
transition and its reservation and error sequence. The ordinary timeout can
yield `ResponseEvidenceError` when an observer is installed. The observer test
successfully records the first HTTP error response before that timeout.
A wake observed before the deadline can continue, subject to the existing
admission decisions.

The test withholds the poll from 249 to 1,002 ms during a one-second sleep
under a 250 ms test deadline. The pending-sleep comparison polls at 250 ms,
and zero-delay controls receive a timely retry. The original loop entered
again in all six late cases. The guarded loop stopped all six. Both measured
chat, stream setup and embedding on 429 and 503. The tests observe a local
attempt signal and the first loopback receipt. The guard checks one sampled
clock at wake. Scheduling after that sample and remote receipt are outside
the claim.

```sh
cargo test --locked -p llm-client --lib test_retry_after_header
cargo test --locked -p llm-client --lib stream_setup_honors_retry_after_and_uses_all_three_retries
cargo test --locked -p llm-client --lib embedding_honors_retry_after_and_records_exact_attempts
cargo test --locked -p llm-client --lib retry_delay_cannot_outlive_the_total_deadline
cargo test --locked -p llm-client --lib tests::ordinary_retry_stops_when_backoff_and_total_deadline_are_ready -- --exact
cargo test --locked -p llm-client --lib tests::late_retry_preserves_allowance_and_evidence_errors -- --exact
```

## H4 projection recovery

The 90-second deadline starts at the monotonic sample from the start of
the first successful Agent readiness probe. The recovery poll requires
a `saved` result observed at or before that deadline. It rounds the
accepted elapsed time only when producing the millisecond report.
[Qualification policy at the source baseline](https://github.com/Wisdoverse/novelworld/blob/aa3d525c66b7280a3cabac73b5a98397bf32abca/docs/QUALIFICATION_POLICY.md#L768).

`projectionObservation_accepts_iff` characterizes the inclusive decision
for arbitrary integer microsecond samples and any report conversion. The witness rejects an
observation at 90.0004 seconds even though it rounds to 90,000 ms. The
model abstracts finite monotonic samples and excludes Python floating
point and tie-rounding behavior. The direct Python regression exercises
adjacent floating-point values and the polling sequence. The separate
orchestration exercise on #1006 checks observation before replay.
A late read gives no evidence about when the database transition itself
occurred.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 tests/e2e/diagnostic_journey_test.py DiagnosticJourneyTest.test_projection_recovery_observes_unrounded_deadline
lean -DwarningAsError=true tools/lean/TimingRetry.lean
```

## Proof controls

| Fault in a disposable model copy | Check that rejects it |
| --- | --- |
| Keep the scheduled base after a missed tick | `delayed_tick_preserves_claim` |
| Let the selected stop leave an idle guard running | `idle_stop` |
| Let an in-flight stop cancel the renewal | `in_flight_stop` |
| Ignore denial or invert operation priority | `failed_renewal` or the simultaneous readiness example |
| Increase the retry cap or ignore a pending timeout | The four-attempt example or `deadline_while_sleep_pending` |

The models check finite local decisions. Runtime scheduling, durable state,
provider I/O, metrics and deployment require separate evidence.

The [grounded chat nearest-rank bound](./ChatLatency.md) checks the fixed-delay
synthetic study and its archived observations.
