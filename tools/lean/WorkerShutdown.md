# Worker shutdown

Issue #969 follows `supervise_workers` in the
[Novel application](../../services/novel-service/src/application/mod.rs)
and [Narrative application](../../services/narrative-service/src/application/mod.rs).
Each supervisor starts a shared deadline when it observes a true stop
value or a closed watch channel. It joins normally completed workers
during grace. When a join times out, it requests cancellation of that
handle and every remaining handle before it awaits any of them.
The identical `supervise_workers` functions, from their signature through
their closing brace and final newline, have SHA-256
`71d9d5f9f453b03857081915c75770b9ec4a2b54b3b4c6418c4df4f0d3b1e152`.

`WorkerShutdown.lean` models the remaining handles in their original
order. For an arbitrary list, every remaining handle receives a request
in the first phase and that phase never waits. The old two-worker trace
waits before requesting cancellation of the second worker. The model
starts at the timeout decision and abstracts over clocks, scheduling,
Tokio's cooperative cancellation, and process termination.

Run the paused-clock regression and pinned Lean model from the repository root.

```bash
cargo test --locked -p integration-tests --test worker_shutdown
cargo test --locked -p novel-service -p narrative-service --lib supervisor_joins_stopped_workers_and_aborts_one_past_the_deadline
cargo test --locked -p narrative-service --lib projection_recovery_stops_
lean -j1 -DwarningAsError=true tools/lean/WorkerShutdown.lean
```

The integration test drives the actual supervisors through both stop paths.
It releases one to four pending jobs after the deadline poll and checks
drop notices without polling the supervisor again. It also checks
in-grace completion and that every handle has finished when the supervisor
returns. These controlled schedules do not establish an operating-system
shutdown deadline.
