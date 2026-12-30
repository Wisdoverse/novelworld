# Operational projections

The models follow source revision `882fd6f919faada7a73c6e60983a53413febd049`.
Run `bash tools/lean/check.sh` from the repository root with the pinned Lean
toolchain. The files are standalone and import the bundled `Init` module.

## Gateway metrics

[OpsGateway.lean](OpsGateway.lean) models the
[Gateway middleware](../../gateway/src/metrics.rs#L19-L64).
Ten exact method names retain their spelling. Every other token uses
`OTHER`, including a lower-case spelling of a standard method. The matched
route template supplies the path label. Without a match, the label is
`unmatched` for every URI. Given finite supplied lists of templates and
statuses, the request counter has at most
`11 × (templates + 1) × statuses` distinct label sets. The duration
histogram's base method/path support has at most `11 × (templates + 1)`
label sets. The bounds assume the supplied lists include every template and
status observed by the middleware.

The gauge changes by one on entry and on dropping the corresponding
guard. The proof covers arbitrary serialized histories of paired
lifetimes. Active identities are exactly those with an entry and no later
exit for that lifetime. Returning, canceling and unwinding all retire the
guard. Dropping an unpolled request leaves the gauge untouched.
Only a returned response contributes to the response counter and duration
sample count. The request ceases to be in flight when the middleware
returns the response, even if its body is still streaming.

The model assumes one recorder and exact integer counts in the observed
floating-point range. IDs distinguish concurrent lifetimes, and each
entered guard emits its matching exit. The model samples after each
observed boundary. It does not model a process abort or partially observed
metrics updates. See the [request accounting contract](../../docs/OPERATIONS.md#gateway-request-accounting).

```bash
cargo test --locked -p gateway --bin gateway metrics::tests::http_methods_and_paths_create_only_bounded_metric_series -- --exact
cargo test --locked -p gateway --bin gateway metrics::tests::request_metrics_match_overlapping_request_histories -- --exact
```

## Gateway readiness

The readiness model in [OpsGateway.lean](OpsGateway.lean) follows
[cache selection and publication](../../gateway/src/main.rs#L45-L84) and the
[readiness response](../../gateway/src/main.rs#L218-L262) at
`b47a6dc26a68e5386237a7f5f048e73d27228aac`. It proves the four-bit
conjunction, selection before and at expiry, and the sample-age distinction.
The witness changes one dependency inside the cache lifetime while the
response still reports healthy. The model assumes a monotonic clock and a
serialized cache decision supplied with a complete refresh. It abstracts the
mutex, cancellation scheduling, HTTP calls, and reachability at response time.
The Gateway tests exercise the real router over all masks and poll a
canceled refresh without publishing it.
Fresh-hit checks assume adjacent calls occur within one cache lifetime.
The expiry checks backdate the cached timestamp.

```bash
cargo test --locked -p gateway --bin gateway authz_matrix_tests::readiness_routes_report_every_dependency_mask -- --exact
cargo test --locked -p gateway --bin gateway observability_tests::readiness_cache_tracks_snapshot_age_and_canceled_refresh -- --exact
```

## Local embedding prestart

[Local embedding prestart](./LocalProbe.md) describes the retry model and
the offline command, profile and registration tests.

## H4 journey source identity

[Journey source identity](./JourneySource.md) documents the stage-bound
turn table, the latest-Canon checkpoint, and their offline tests.

## LLM retry warning

[OpsRetry.lean](OpsRetry.lean) models the structured fields emitted by
[`log_retry`](../../crates/llm-client/src/client.rs#L682-L721).
Chat, stream setup and embedding supply the operation, retry status and
attempt. The message and maximum retry count are fixed. Error kind
comes first from a typed API status, then a transport error, then JSON
decode failure or generic client failure. A transport timeout takes
precedence over a connection classification. The API status driving
the category and the retry status field both retain their respective
roles.

Changing arbitrary private payload bytes while preserving typed facts and
retry context leaves every projected field equal. The model assumes the
downcasts and timeout and connection predicates have already classified
the error. It excludes tracing subscriber context, log delivery, and
whether a retry is eligible.
[The retry logging tests](../../crates/llm-client/src/client.rs#L723)
exercise synthetic payload changes and a query-bearing URL.

```bash
cargo test --locked -p llm-client --lib client::retry_log_tests::retry_log_fields_are_invariant_to_private_error_data -- --exact
cargo test --locked -p llm-client --lib client::retry_log_tests::retry_log_omits_query_bearing_provider_url -- --exact
```

## Marked cold restore before migration

[OpsRestore.lean](OpsRestore.lean) follows #1015 at source revision
`8ac5751e9a45957a13401c5c451556706cb98839`.
Both the [cold checkout](../../infra/docker/release.sh#L582-L585) and the
[ordinary checkout](../../infra/docker/release.sh#L666-L669) require a
successful, empty [Git status](../../infra/docker/release.sh#L112-L117)
before and after checkout. A failed inspection with empty output
satisfied the earlier output-only guard.

For a marked cold restore with no current or previous manifest, assume
qualification scope, PostgreSQL cache mode, a matching validated marker,
and successful earlier checkout, pull, and preflight checks.
The [restore commands](../../infra/docker/release.sh#L593-L610) stop the
seven managed services with a 120-second timeout, sync the marker, start
PostgreSQL, and attempt migration in that order. The model assumes
serialized calls that abort the remaining sequence on failure. For any
successful prefix it records the first failed call, with no later calls.
A migration attempt requires all three preceding commands to have
returned successfully. A failed stop may leave some services stopped.
The model excludes actual quiescence, persistence, retry effects, and
the later sync that follows marker removal.

Run `tests/e2e/release_state_drill.sh` from a disposable full-history
checkout without a secrets file. The drill checks status failures on
both sides of checkout and uses command doubles for the order and retry
histories. Run `lean -DwarningAsError=true tools/lean/OpsRestore.lean`
for the model in isolation.

## Cold adoption summary

[OpsAdoption.lean](OpsAdoption.lean) follows
[`report_cold_adoption_status`](../../tests/e2e/diagnostic_budget_lifecycle.py#L75-L132).
Only exact members of the fixed failure list set their individual
failure flags. The reporter considers the one recorded primary failure.
A known primary code sets its corresponding flag. A nonempty unknown
code sets the unclassified flag and yields no named primary flag.
Missing, empty or unusable primary evidence leaves those flags false.

Snapshot keys, base-image presence and a nonempty base timing map record
that the report contained those stages. They do not prove that the stages
succeeded. The separate flags for stopped payers, reconciled metrics and
an unchanged stack require explicit true observations. Missing or
unreadable evidence cannot set success flags. The model projects recognized
Boolean fields and key presence after Python shape checks. It leaves out
private values, possible observation errors after field collection, report
publication and the actual adoption run.

```bash
python3 tests/e2e/diagnostic_budget_lifecycle_test.py \
  DiagnosticBudgetLifecycleCleanupTest.test_cold_adoption_status_is_private_boolean_summary_and_best_effort \
  DiagnosticBudgetLifecycleCleanupTest.test_cold_adoption_failure_flags_match_exact_codes_without_exposing_private_data \
  DiagnosticBudgetLifecycleCleanupTest.test_cold_adoption_status_projects_only_first_primary_failure_and_base_timings
```

The #958 extension follows source revision `15e65af19073b2a6dd32bd2003f34e1642d82f41`.
The [Journey recorder](https://github.com/Wisdoverse/novelworld/blob/15e65af19073b2a6dd32bd2003f34e1642d82f41/tests/e2e/live_deepseek_journey.py#L2574-L2582)
keeps the first code and stage and records each failure code once.
`appended_failures_preserve_primary` covers arbitrary later sequences.
`metric_flag_matches_history` relates exact allowed flags to membership
in the input history, so order and repeated occurrences leave those flags
unchanged. A gateway failure before a metric error sets the named gateway
primary flag. Reversing the order keeps the metric flag and makes the
primary unclassified.

The model starts after the Journey normalizes the caller's code to a valid
lower-case token or `unexpected_diagnostic_failure`. The primary field starts
absent or contains a code and stage. The
Boolean projection starts after the Python report-shape checks. The model
ends at the projected values. The test checks serialization and file
publication in fresh private directories using synthetic
[metric reconciliation](https://github.com/Wisdoverse/novelworld/blob/15e65af19073b2a6dd32bd2003f34e1642d82f41/tests/e2e/diagnostic_journey.py#L748-L792)
failures. The 336 histories include both original cases and vary order,
repetition, gateway placement and report mode independently.

```bash
PYTHONDONTWRITEBYTECODE=1 python3 tests/e2e/diagnostic_budget_lifecycle_test.py \
  DiagnosticBudgetLifecycleCleanupTest.test_cold_adoption_reports_real_metric_failures_and_preserves_primary
```

## Exact image reference cleanup

[OpsImages.lean](OpsImages.lean) models decisions in
the [fixture reference registration](../../tests/e2e/diagnostic_budget_lifecycle.py#L535-L593).
Each eligible removal has the exact recorded name and image identity
and is present among that image's corresponding tags or digests.
A digest is ineligible while a tag remains in its repository. A tag is
ineligible if an associated digest in its repository has an unknown or
mismatched recorded identity. An image used as a source also needs a
different tag or a different digest outside the fixture repository.
An unavailable inspection, a retargeted name and an unrecorded identity
cannot authorize removal.

The final listing decides whether the image stage is clean.
An exact recorded reference or any SHA-256 reference in a tracked fixture
repository remains a residual. This catches a digest after its tag is
gone or after a push whose acknowledgement was lost. An unavailable
inventory leaves cleanup unproven when references were tracked. An
ambiguous remove can still be resolved by a successful final listing.
The outer cleanup also verifies each original source name against its
saved ID.
[The image and inventory decisions](../../tests/e2e/diagnostic_budget_lifecycle.py#L1208-L1255)
and [source ID verification](../../tests/e2e/diagnostic_budget_lifecycle.py#L1299-L1318)
implement these checks.

The model assumes correctly parsed reference names, one writer for each
fixture repository, and accurate inspections and final inventory. It proves
which references are eligible to request for removal and what the image
observations justify. Docker atomicity, container, volume and network
cleanup and actual deletion are outside this model.

```bash
python3 tests/e2e/diagnostic_budget_lifecycle_test.py \
  DiagnosticBudgetLifecycleCleanupTest.test_image_cleanup_removes_exact_owned_references_across_registry_sizes \
  DiagnosticBudgetLifecycleCleanupTest.test_image_cleanup_checks_remaining_refs_and_verifies_applied_timeout \
  DiagnosticBudgetLifecycleCleanupTest.test_image_cleanup_preserves_source_id_without_other_references \
  DiagnosticBudgetLifecycleCleanupTest.test_image_cleanup_preserves_unrecorded_digest_after_ambiguous_push \
  DiagnosticBudgetLifecycleCleanupTest.test_image_cleanup_fails_when_final_inventory_is_unavailable \
  DiagnosticBudgetLifecycleCleanupTest.test_cleanup_preserves_and_verifies_source_image_identity
```

These tests mock the Docker calls in the lifecycle harness.

## Proof controls

Check faults on disposable copies with the pinned Lean command. Verify a
concrete changed output and recheck the original theorem.

| Changed model behavior | Original theorem |
| --- | --- |
| Expose an arbitrary method token | `every_method_has_a_bounded_label` |
| Omit the gauge decrement on cancellation | `guard_preserves_exact_active_count` |
| Derive a retry warning field from private payload bytes | `private_bytes_do_not_change_warning` |
| Report unrecognized failure flags | `failure_flags_match_exactly_the_allowlist` |
| Overwrite the recorded primary with a later failure | `appended_failures_preserve_primary` |
| Allow removing the last source image reference | `a_source_image_requires_another_reference` |
| Assume cleanup succeeded when final inventory is unavailable | `unavailable_inventory_cannot_confirm_cleanup` |

Compare the linked owners against the sync revision when changing a
modeled decision. The guide and models should change together.
