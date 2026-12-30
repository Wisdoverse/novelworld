# Public recovery decisions

These models follow source revision `111575112fe19eb07c6464a0595653eabfea3593`.
Run `bash tools/lean/check.sh` from the repository root with the pinned Lean
toolchain. The modules are standalone and import the bundled `Init` module.

## Retained source

[PublicRetainedSource.lean](PublicRetainedSource.lean) models the
[Novel object storage read](../../services/novel-service/src/infrastructure/object_storage.rs#L139-L169).
The reader takes at most 32 MiB plus one byte. For every object length at
or below the cap it reads the whole payload without changing its bytes.
For a longer object it observes the extra byte and fails rather than
accepting a truncated source. A body read failure is storage unavailable.
Only the exact SDK service error code `NoSuchKey` is an absent object.
`NoSuchBucket`, an uncoded 404 and a transport failure are unavailable.
A successful zero-byte read is a present object.

The [source replay handler](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/services/novel-service/src/application/handlers/mod.rs#L2445-L2499)
requires a retained key and configured storage. Missing source leads to
re-upload guidance. A storage error leads to the storage retry guidance
before the attempt ceiling. An invalid source, a processing budget failure
and an unclassified parser task failure retain their distinct meanings.
The model assumes the SDK has decoded the service error and reports any
error encountered within the bounded read. It does not interpret real
network bytes, parser results, allocation or I/O deadlines.

```bash
cargo test --locked -p novel-service --lib infrastructure::object_storage::tests::adapter_preserves_source_objects_and_replay_boundaries -- --exact
cargo test --locked -p integration-tests --test repository_contracts source_stage_retry_stores_distinct_recovery_guidance -- --exact
```

The first command uses the merged loopback adapter test. The second uses
the [disposable PostgreSQL setup](../../CONTRIBUTING.md#backend) and checks
the stored failure guidance.

## Import attempts and the shelf

[PublicImport.lean](PublicImport.lean) follows the
[typed import classifier](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/services/novel-service/src/application/handlers/mod.rs#L1331-L1444).
Source and bounded-processing failures take precedence over provider
guidance, then the Canon-specific and analysis-step failures. The nearest
typed provider or analysis cause wins within its own group. Unrecognized
causes use the generic processing failure. Arbitrary changes to private
cause text leave the stable code and persisted message identical.

[ImportShelf.lean](ImportShelf.lean) models the client partition by accepted
prefix length and uncertain batch length. It recovers the exact three
regions and reconstructs the original order. Confirmed rejection uses an
empty uncertain batch. The model assumes the input order and response
classification supplied by the UI and client. It leaves network delivery,
admission, and shelf membership to their implementations.

For #981, run the focused Vitest files
`src/entities/novel/api.test.ts`, `src/pages/shelf/ui/ShelfPage.test.tsx` and
`src/features/novel-world-series/ui/WorldSeriesDialog.test.tsx` from
`frontend`. The planner cases use synthetic sizes. The mutation test uses
browser-side file objects and a mocked HTTP client. The cases cover
sequential dispatch, polling, shelf membership by ID, and series
confirmation with an entered name.

The per-job budget permits three claims, including the first. The model
proves the count for arbitrary serialized claim histories with the other
admission guards already satisfied. The
[repository](../../services/novel-service/src/infrastructure/persistence/novel_pg_repo.rs#L39-L70)
terminally marks an otherwise claimable exhausted job. A still-live lease
can also block a claim. The typed failure code remains unchanged when the
handler changes the suggested action at the ceiling. Missing, unusable and
invalid source, processing budget and truncated output keep their original
re-upload guidance. Provider balance and rejection retain their
administrator guidance with re-upload. Canon validation keeps a distinct
re-upload message. The other retry guidance becomes the generic exhausted
message.

The [shelf](../../frontend/src/pages/shelf/ui/ShelfPage.tsx#L22-L48) recognizes
exact persisted strings in its own allowlist. It shows a local notice in
place of the persisted text and offers the matching retry or import action.
The recognized legacy notice retains its older guidance and retry action.
Unknown or absent strings use the generic notice and retry action.
[The card selection](../../frontend/src/pages/shelf/ui/ShelfPage.tsx#L184-L215)
keeps the raw string out of the visible error.

These proofs start from the typed error chain and the persisted message.
Lease ownership, SQL, provider work and translated wording remain outside
the model.

```bash
cargo test --locked -p novel-service --lib application::handlers::import_failure_guidance_tests::typed_failures_publish_safe_reader_guidance_across_attempts -- --exact
cargo test --locked -p integration-tests --test repository_contracts import_claims_are_capped_and_terminate_with_budget_exhausted -- --exact
```

From `frontend`, run `pnpm test src/pages/shelf/ui/ShelfPage.test.tsx`.
The commands use the [#828 typed guidance matrix](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/services/novel-service/src/application/handlers/mod.rs#L1451-L1617)
and the [#832 shelf action cases](../../frontend/src/pages/shelf/ui/ShelfPage.test.tsx).

### Overlapping shelf retries

One page-level retry observer handled every card at `38306a89`.
Each mounted card now owns its retry observer and feedback under its novel ID.
[Before the fix](https://github.com/Wisdoverse/novelworld/blob/38306a89dd21dbff1cc0d74ed9e0f2dc73442386/frontend/src/pages/shelf/ui/ShelfPage.tsx#L338).
[Current card](../../frontend/src/pages/shelf/ui/ShelfPage.tsx#L70).

A list refetch may reorder the cards without moving pending state to another
novel. The existing mutation still invalidates the shelf list on acceptance.
[ImportShelf.lean](ImportShelf.lean) projects arbitrary event histories to
each key and shows how a shared observer can lose the first book's pending
state and result notice. A pending card records its own outcome once and
clears pending. The model assumes stable mounted keys and that each
settlement belongs to the card's current pending request. The mounted
test checks the React observer lifetime and localized notices.

From `frontend`, run `pnpm test src/pages/shelf/ui/ShelfPage.retry.test.tsx`.
The case matrix uses the application query client and synthetic HTTP replies
to exercise both result assignments and response orders, with solo and
sequential controls. It checks pending click refusal, the exact notice
channel and wording after each response, and list reorder after a
successful retry.

### Overlapping shelf removals

The page-owned mutation at `eddbd49137ae9ab1bf5b8734a7ac07a4214363f0`
used one per-call observer for multiple removals.
[Before the fix](https://github.com/Wisdoverse/novelworld/blob/eddbd49137ae9ab1bf5b8734a7ac07a4214363f0/frontend/src/pages/shelf/ui/ShelfPage.tsx#L442-L453).
The [shelf](../../frontend/src/pages/shelf/ui/ShelfPage.tsx) now awaits
each removal separately, checks its mounted root and compares the
initiating reader with the live auth store before reporting the result.
The [route](../../frontend/src/app/App.tsx) keys the page by reader ID.
A refetch can remove the card while the initiating page still owes a
notice. On success the existing mutation clears recovery for the
initiating reader and book and invalidates the shelf and catalog.

[ImportShelf.lean](ImportShelf.lean) checks ordered notices for eligible
settlements and suppression when either owner check fails. It assumes
one settlement per dispatched request and observes the current mount
and reader at delivery. The model covers the feedback decision and
leaves transport, storage and React scheduling to the runtime checks.

From `frontend`, run `pnpm test src/app/App.shelf-removal.test.tsx`.
The 13 mounted cases cover both outcome assignments and completion
orders, sequential removals, early card removal, navigation, reader
replacement, and a reader handoff while the old card remains attached.
They exercise the real route, auth store and query cache with synthetic
HTTP replies and verify exact notices and scoped recovery records.
[#1099](https://github.com/Wisdoverse/novelworld/issues/1099)

### Public JSON and immediate upload failures

The #949 checks follow source revision `ce1556350d7b147937658766f9284ee0f93478f4`.
The [Novel serializer](https://github.com/Wisdoverse/novelworld/blob/ce1556350d7b147937658766f9284ee0f93478f4/services/novel-service/src/domain/entities/novel.rs#L39-L72)
preserves absence and exactly the 20 allowlisted messages. Other stored text
becomes the generic processing failure. `projection_is_idempotent` checks
this projection for arbitrary optional strings. `projection_then_shelf`
composes it with the shelf notice and action. Unrecognized text becomes the
generic retry notice after serialization. A typed provider balance failure at
the attempt ceiling retains the administrator and re-upload guidance.

The proof models exact equality on decoded strings, including whitespace.
Rust tests exercise JSON and the separate [upload and retry mappers](https://github.com/Wisdoverse/novelworld/blob/ce1556350d7b147937658766f9284ee0f93478f4/services/novel-service/src/interface/http/mod.rs#L1063-L1128).
The [import modal](https://github.com/Wisdoverse/novelworld/blob/ce1556350d7b147937658766f9284ee0f93478f4/frontend/src/features/novel-import/ui/NovelImportModal.tsx#L84-L115)
uses specific localized guidance for a single upload. When a batch gets 5xx,
the [batch client](https://github.com/Wisdoverse/novelworld/blob/ce1556350d7b147937658766f9284ee0f93478f4/frontend/src/entities/novel/api.ts#L670-L709)
marks acceptance unknown and the modal asks the reader to check the shelf.
The UI tests exercise both languages with local responses. The proof covers
neither handler metadata nor translations.

```sh
lean -j1 -DwarningAsError=true tools/lean/PublicImport.lean
cargo test --locked -p novel-service --lib public_serialization_preserves_legacy_guidance_and_redacts_near_matches
cargo test --locked -p novel-service --lib import_unavailable_errors_keep_safe_codes_and_retry_headers
```

From `frontend`, run `pnpm test src/features/novel-import/ui/NovelImportModal.test.tsx`.

## Narrative game rules

[PublicGameRules.lean](PublicGameRules.lean) follows the
[Novel client failure branch](../../services/narrative-service/src/infrastructure/http/novel_client.rs#L463-L512)
and the [public Narrative encoder](../../services/narrative-service/src/interface/http/mod.rs#L312-L367).
An HTTP 409 with a parsed positive Retry-After value takes precedence over
every response body. It produces public 409, the in-progress code and the
same delay. Missing, invalid and zero values leave classification to the
exact status and code. Three supported source, progress and exhausted codes
require 422. Three Canon and series availability codes require 409.
Unknown or mismatched pairs become 503 with `service_unavailable`.
The supported typed rejections retain their exact paired public status
and code with no retry header. Private upstream body text cannot change
the result.

The model starts at a non-success response with the header and error code
already decoded. A decoded header is the Rust decimal `u64` result.
Successful template decoding, validation and binding checks follow a
different branch. The proofs do not cover issuance, HTTP delivery or the
user's actual ability to generate rules.

```bash
cargo test --locked -p narrative-service --lib infrastructure::http::novel_client::tests::game_rule_http_status_code_and_retry_hint_classify_errors -- --exact
cargo test --locked -p narrative-service --lib interface::http::principal_contract_tests::game_rule_errors_keep_the_exact_public_response -- --exact
```

Both commands use the integrated [#860 client matrix](../../services/narrative-service/src/infrastructure/http/novel_client.rs#L1106)
and [public response matrix](../../services/narrative-service/src/interface/http/mod.rs#L1208).

## Proof controls

Check faults on disposable copies with the pinned Lean command. First check
the changed behavior in a concrete example. Then check the matching
original theorem.

| Changed model behavior | Original theorem |
| --- | --- |
| Read only up to the cap | `one_extra_byte_bounds_every_read` |
| Treat every storage 404 as absent | `only_missing_key_is_absent` |
| Persist private cause text | `private_error_text_does_not_change_public_projection` |
| Treat an unknown shelf message as the legacy notice | `unknown_persisted_messages_fall_back` |
| Classify a game-rule error by code alone | `typed_rejection_needs_matching_status_and_code` |
| Let the body override a positive 409 delay | `positive_conflict_hint_precedes_every_body` |

Compare the linked owners against the sync revision when changing a
modeled decision. The guide and models should change together.
