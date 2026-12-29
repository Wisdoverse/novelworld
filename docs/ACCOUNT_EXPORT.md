# Account Export Contract

`GET /api/account/export` downloads the acting user's portable NovelWorld data
as newline-delimited JSON. The Gateway derives the subject only from the
validated JWT; callers cannot select another account.

## Wire format: `account-export-v1`

Successful responses use `application/x-ndjson`, `Cache-Control: no-store`, an
attachment filename containing only the user UUID and UTC date, and no
`Content-Length`. Records appear in this order:

1. one `manifest` with `schema: account-export-v1`, the user UUID, creation
   time, `snapshot: service-local`, and the ordered service list;
2. `service_start`, zero or more `record` lines, then `service_complete` for
   each of `user`, `novel`, `agent`, and `narrative`;
3. one final `complete` record with `schema: account-export-v1`.

The final record is the only completeness proof. A dependency error, timeout,
or client disconnect terminates the stream without it. Consumers must not
present or import a file whose final non-empty line is not that record.

Every `record` has this shape:

```json
{"type":"record","service":"novel","kind":"chapter","data":{}}
```

Text is serialized as JSON, so embedded newlines and other untrusted characters
never create additional records.

## Included records

| Service | Kinds |
|---|---|
| user | `profile` |
| novel | `novel`, `chapter`, `character`, `character_relationship`, `canon_story_model`, `reading_progress`, `world_series`, `novel_world_series`, `world_series_contribution` |
| agent | `chat_message`, `character_memory` |
| narrative | `narrative_node`, `user_choice`, `world_state`, `player_chapter`, `world_turn`, `world_source_operation` |

Profile fields include identity, email, display/avatar metadata, role,
verification state, and account timestamps. Novel and character records retain
provider-returned asset URLs, not provider-hosted bytes. Narrative nodes include
the user's own nodes and shared/canonical nodes referenced by that user's
choices.

`world_series` exports the reader-owned confirmed definition, stable source
book identity, and a safe immutable source-template snapshot when one has been
bound; a pending series has a null snapshot. `novel_world_series` exports that reader's shelf
associations. Source provenance remains the original novel/version/chapter
identity. Export does not turn those records into shared player state.

`world_series_contribution` exports only the reader's currently enabled consent
rows (`series_id`, `enabled: true`, `created_at`). Missing rows mean disabled;
withdrawal removes them. It contains no donor identities, support counts or
cached community recommendations.

`world_source_operation` exports the acting reader's exact operation identity,
observed turn/source, admitted chapter and terminal metadata. It does not grant
another reader access or replace the current world with a replay snapshot.

Every narrative record's data carries a uniform source label so clients can
programmatically separate canonical history, reader-created history, and
generated prose (H4): canon (source-anchored narrative nodes), reader (reader
choices, reader-triggered chapters, world turns without a committed transition,
and world states that never opened an open world — their content is the
reader's own decisions and the choice consequences, whether or not those
consequences were model-written), generated (LLM-authored player branches and
continuation chapters), and mixed (completed world turns and open-world states
that combine reader actions with generated prose).

Canon-story-model records (the novel fragment) carry `source = canon` only
for schema v1 with at least one fact and numeric confidence of at least one
on every present fact. This covers the nine fact arrays and the ending
snapshot. Empty arrays and omitted sections add no facts. Unknown sections,
malformed containers, and missing or nonnumeric fact confidence yield
`uncertain`. A sub-one numeric confidence anywhere in the content also
yields `uncertain`. This label reflects stored confidence. It does not
validate the rest of the model. The full union of labels remains
`canon`, `reader`, `generated`, `mixed`, and `uncertain`. Only
canon-story-model records can carry `uncertain`.

World-turn records include the portable action, status, committed transition
and exact replay result when present. Explicitly excluded data includes password hashes, access and refresh tokens,
runtime LLM keys, internal service tokens, source object keys, chat-turn
and world-turn fingerprints, leases, and failure codes, vector embeddings and memory access metadata,
Redis projections, chapter search chunks, provider logs/asset bytes, and
operator backups.

## Consistency and resource limits

Each data service owns an internal-token-authenticated endpoint and reads its
allowlisted records with one ordered PostgreSQL statement. That statement has a
consistent service-local snapshot and streams rows with backpressure. The four
snapshots are taken sequentially, so the export is portable data, not a
distributed point-in-time backup.

Each Gateway process permits at most two simultaneous exports and enforces one
15-minute deadline across all fragments. It streams with bounded server memory
and stores no export artifact, temporary file, or queued job. Dropping the
client stream releases the permit and downstream database query.
