# Reservation acknowledgement wire decisions

The model follows source revision `0f50f50428a7d328b7ec62209a58e347d9f0a8b7`.
Run `bash tools/lean/check.sh` from the repository root with the pinned Lean
toolchain. The module is standalone and imports bundled `Init`.

## Decoding before the grant decision

[WireReserve.lean](WireReserve.lean) starts at the parsed response. The
decoder requires a map at the root, in `binding`, and in `reservation`.
The root needs `binding`, `attempt_id`, `ordinal` and `reservation`.
The binding needs `contract`, `profile`, `profile_sha256` and `budget_id`.
The reservation needs `attempts`, `tokens` and `cost_micro_cny`.
A map must have exactly the required field multiset. Missing, duplicate
and unknown names fail independently. Reordering the named entries in
any slot preserves its decoding. Every required scalar must also decode.
[The object visitor and wire structs](../../crates/llm-client/src/diagnostic_budget.rs#L40-L125)
supply these checks.

The model assumes JSON framing and Unicode decoding have already produced
typed values and field names, without dropping duplicate entries.
A string's UUID classification stands for the actual parser's canonical
RFC 4122 version-4 check. The model uses opaque UUID identities. A scalar
classified as unsigned must fit `u64`. It leaves numeric tokenization,
UUID parsing, and JSON transport outside the proof. The derived-struct
counterexamples use complete sequences of synthetic fields in declaration
order. All three positional forms can decode under the derived-layout
model. Each form independently fails at its corresponding strict reserve slot.

## Dispatch and settlement boundaries

[The shared control transport and grant check](../../crates/llm-client/src/diagnostic_budget.rs#L382-L552)
require a timely completed HTTP 200 response with a body of at most
4,096 bytes. An advertised length above the bound also fails.
The model represents transport failure, decoding failure and the
bounded control timeout as missing evidence. The total deadline remains
fixed, and a decoded acknowledgement observed at or after it is late.

A typed acknowledgement authorizes a dispatch only with the exact
request binding, attempt ID and full quote, and an ordinal from one
through the compiled profile maximum. The proof covers one locally ready
budgeted attempt after operation and request validation. Each such
rejection after a sent reserve request leaves one control request and
zero provider dispatches. A preflight failure can send zero control
requests. A recognized timely response allows one dispatch. Synchronous
chat and stream setup share `reserve_attempt`, and budgeted embedding calls
`reserve_embedding`. Both helpers use the same `request_grant` decoder.
Ordinary ready unbudgeted calls have no reserve request. The model leaves
provider outcomes and later status retries outside this pre-dispatch
decision. See [synchronous chat](../../crates/llm-client/src/client.rs#L213-L243),
[stream setup](../../crates/llm-client/src/client.rs#L455-L475), and
[embedding](../../crates/llm-client/src/client.rs#L557-L574).

Settlement follows known provider work and uses a separate derived
`SettlementResponse`. Its root, binding and usage do not use the reserve
object visitor. The modeled full positional settlement has all required
fields, a nullable cached input and exact matching contents. A named usage
object can omit its optional cached input. The settlement proof scope is
that layout and acknowledgement equality, after applicable usage
validation. It does not impose the reserve map-only rule or authorize a
new provider call. See [the settlement wire and check](../../crates/llm-client/src/diagnostic_budget.rs#L128-L153)
and [settlement validation](../../crates/llm-client/src/diagnostic_budget.rs#L554-L593).

A matching quote with positive tokens and zero micro-CNY can authorize a
dispatch when the profile supplied that quote. The migrated cost check
also permits zero. That database constraint is separate from application
eligibility. It does not authorize an arbitrary quote, demonstrate receipt
durability, or prove that a particular deployment applied the migration.
[Migration 0037](../../infra/postgres/migrations/0037_diagnostic_zero_cost_reservation.sql)
changes the cost lower bound.

## Executable regressions

The [reserve acknowledgement tests](../../crates/llm-client/src/diagnostic_transport_tests.rs#L511-L711)
check positional and other malformed control replies in loopback chat
and embedding. Those cases verify one control request and zero provider
requests per operation. Stream setup shares the reserve helper with
synchronous chat and has a separate settlement regression. The [migration contract](../../tests/integration/tests/legacy_migration.rs)
uses disposable PostgreSQL and checks actual zero-cost receipts on fresh
and upgraded schemas.

```bash
cargo test --locked -p llm-client --lib diagnostic_transport_tests::positional_reserve_acknowledgements_never_dispatch -- --exact
cargo test --locked -p llm-client --lib diagnostic_transport_tests::unknown_reserve_acknowledgements_never_dispatch_or_retry -- --exact
cargo test --locked -p llm-client --lib diagnostic_transport_tests::recognized_reserve_acknowledgements_dispatch_and_settle -- --exact
cargo test --locked -p llm-client --lib diagnostic_transport_tests::control_provider_and_settlement_deadlines_are_typed_and_never_retry -- --exact
cargo test --locked -p llm-client --lib diagnostic_transport_tests::budgeted_embedding_requires_reserve_usage_and_settlement_before_return -- --exact
cargo test --locked -p llm-client --lib diagnostic_transport_tests::stream_requires_settlement_before_finished_and_never_refunds_a_drop -- --exact
cargo test --locked -p integration-tests --test legacy_migration zero_cost_diagnostic::zero_cost_reservations_work_on_fresh_and_upgraded_schemas_and_replay -- --exact
```

## Proof controls

Check faults on disposable copies with the pinned Lean command. First check
the changed behavior in a concrete example. Then recheck the original
theorem. The reserve controls independently admit a positional root,
binding or reservation, ignore duplicate keys, allow a late acknowledgement
or impose a positive-cost threshold. Another accepts a non-200 envelope. Each violates the corresponding
original law. The proof covers only the modeled wire and dispatch decision.
