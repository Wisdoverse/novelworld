# Local embedding prestart

Issue #976 covers `Journey.prestart_v5` and the prestart failure branch of
`run_diagnostic` in the
[offline runner](https://github.com/Wisdoverse/novelworld/blob/afa47d1949fe82b77cdc9cf63a0dd9153497b623/tests/e2e/live_deepseek_journey.py).
The classification harness uses only synthetic command results and a fake
monotonic clock. For health, timeouts and curl exits 6, 7, 22 and 28 are
retryable. A retryable failure observed at or beyond 1,200 seconds stops.
Earlier retryable failures sleep for one second before the next probe.
Success advances to model info and embedding. Other errors stop immediately,
even when the deadline has passed.

`LocalProbe.lean` proves that any finite prefix of early retryable failures
adds one sleep per observation and leaves the suffix decision intact.
A prefix with no decision remains unresolved. The model assumes correct
classification and elapsed timestamps. It abstracts over command
execution, scheduling, ledger persistence and cleanup. The Python harness
checks exact Docker arguments and request bytes, stage order, V7 thread
limits, and the synthetic registration freeze before Started.

```bash
lean -j1 -DwarningAsError=true tools/lean/LocalProbe.lean
python3 tests/e2e/diagnostic_journey_test.py \
  DiagnosticJourneyTest.test_v5_v6_prestart_proves_keyless_pinned_runtime_and_vector \
  DiagnosticJourneyTest.test_local_diagnostic_native_compose_uses_captured_profile_image
```

These tests do not establish service readiness or an operating-system
deadline.
