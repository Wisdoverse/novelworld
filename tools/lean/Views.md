# Reader history and chapter evidence views

The #897 models combine the ordered snapshots and row checks from #881
with the reader guards and final publication checks from #876. Their
source baseline is
[`ac8324380e3e2922cfdf89f7300cc2452e56a37f`](https://github.com/Wisdoverse/novelworld/tree/ac8324380e3e2922cfdf89f7300cc2452e56a37f).
Run the #872 runner or check the files with Lean 4.37.1 on `PATH`.

```sh
for proof in tools/lean/Views*.lean; do
  lean -j1 -DwarningAsError=true "$proof" || exit
done
```

Compare the linked source and tests when changing row selection, ordering,
reader verification or evidence batching. Update the proof and its witness
together. Revert all three models and this guide together.

## History pages and prompt candidates

[Both PostgreSQL queries](https://github.com/Wisdoverse/novelworld/blob/ac8324380e3e2922cfdf89f7300cc2452e56a37f/services/agent-service/src/infrastructure/persistence/pg_chat_repo.rs#L471-L644)
join messages to completed turns. Messages match the requested character,
user and novel, agree with the turn chapter and carry a proven positive
persona marker no higher than the turn chapter. The chapter must be at or
before current progress. The turn matches self with no reader character ID
or the exact selected reader character ID. `ViewsHistory` represents
invalid identity combinations as missing.

The fixed input snapshot assumes #881's descending timestamp, descending
turn ID with nulls last, character before user before other roles, and
descending message ID. The legacy page uses the observed Boolean plain
input match. Opting in removes only that extra filter. Pagination applies
offset and limit to the filtered order. When chapter chat displaces a
plain row, the same opted-in page can omit a row from the legacy page.
Filtering after a limited selection can also leave an empty legacy page
despite an eligible plain row. The UI reverses the returned page for display.

Recent prompt candidates use the joined guard regardless of the history
opt-in. After SQL filtering and its limit, the repository reverses that
prefix. [MemoryManager](https://github.com/Wisdoverse/novelworld/blob/ac8324380e3e2922cfdf89f7300cc2452e56a37f/services/agent-service/src/domain/services/memory_manager.rs#L620-L655)
then checks persona provenance again, with no backfill beyond the limit,
and projects roles and bounded text. The model accepts that second check
as a predicate. For rows faithful to the SQL projection it uses the same
chapter and persona bounds. Text truncation and the rest of the prompt are
outside the row-order proof.

```sh
cargo test --locked -p integration-tests --test repository_contracts chat_history_is_scoped_by_the_committed_reader_identity
cargo test --locked -p agent-service --lib chapter_chat_uses_literal_source_and_proven_recent_history_only
```

## Verified reader revision

[The history hook](https://github.com/Wisdoverse/novelworld/blob/ac8324380e3e2922cfdf89f7300cc2452e56a37f/frontend/src/features/character-chat/api/useChatHistory.ts)
sends the displayed positive chapter and the bound reader character ID when
in character mode. It is disabled for an unresolved identity.
[Agent](https://github.com/Wisdoverse/novelworld/blob/ac8324380e3e2922cfdf89f7300cc2452e56a37f/services/agent-service/src/application/handlers/mod.rs#L1670-L1710)
first resolves the owned character and validates the server reading context.
The expected chapter and optional reader character ID must match that first
read to enable chapter-chat history. A mismatch fails before fetching the
page. After fetching, [confirmation](https://github.com/Wisdoverse/novelworld/blob/ac8324380e3e2922cfdf89f7300cc2452e56a37f/services/agent-service/src/application/handlers/mod.rs#L316-L327)
compares the entire `ReadingContext`, including user, novel, reader name,
identity type and deviation mode. A missing final context or a differing
context gives a reading conflict. A read error propagates as unavailable.
The model assumes page I/O succeeded when reached.

A successful guarded response establishes the verified opt-in and equal
endpoint readings. The comparisons have no world identifier, world
fingerprint or observation sequence. The world may advance or be replaced
with another world while the checked reading stays equal. Even the reading
can change temporarily and return to the original values between
observations. The [#876 publication premise](./Reader.md#displayed-authority-and-chat-revision)
for a newly generated chat turn is separate. Its final world read must
supply the claimed revision, and lease confirmation and the repository write
must succeed before commit. The history guard alone cannot provide that
premise.

```sh
cargo test --locked -p agent-service --lib mismatched_client_view_stops_sends_and_history_before_turn_or_provider_work
cargo test --locked -p agent-service --lib chat_world_revision_histories
```

## Evidence batches

[Novel's handler](https://github.com/Wisdoverse/novelworld/blob/ac8324380e3e2922cfdf89f7300cc2452e56a37f/services/novel-service/src/application/handlers/mod.rs#L3904-L3931)
skips a batch query for an empty request. Request chapter numbers are a
set. The [repository](https://github.com/Wisdoverse/novelworld/blob/ac8324380e3e2922cfdf89f7300cc2452e56a37f/services/novel-service/src/infrastructure/persistence/chapter_pg_repo.rs#L414-L433)
uses `ANY` within the exact novel scope and specifies no ordering. The
model's filtered snapshot is a membership specification. Returned rows
become a number-keyed map. The model keeps their order only to name the
input witness and proves that permuting rows preserves validity. Missing
requested numbers are allowed. A foreign novel, unexpected number or
repeated returned number rejects the entire batch, even when two rows
with the same number have different IDs. A repository error also
rejects the batch. The foreign-row example changes only the novel ID of
an otherwise eligible chapter.

```sh
cargo test --locked -p novel-service --lib source_chapter_batch_omits_missing_rows_and_rejects_bad_results
cargo test --locked -p novel-service --test world_source_http source_relationship_routes_use_owned_chapters_and_independent_reader_progress -- --ignored
```

The second command requires an explicitly disposable `TEST_DATABASE_URL`.

## Proof controls

| Fault in a disposable model copy | Check that rejects it |
| --- | --- |
| Limit before applying the legacy guard | The first-page example with a newer chapter chat and an older plain turn |
| Skip the final reader comparison | The rewind example |
| Trust a returned row from a different novel | `foreign_row_rejected` and the foreign-row example |

These models cover the specified decisions for supplied observations.
SQL execution, snapshot consistency, browser scheduling and live
publication need separate evidence.
