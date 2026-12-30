# Chapter evidence reuse and private matching

The #892 decision models extend #708. They use the Lean 4.37.1 standard
library with the #872 runner. From the repository root, run:

```sh
for proof in tools/lean/Catalog*.lean; do
  lean -j1 -DwarningAsError=true "$proof" || exit
done
```

The source baseline is
[`87f923c632fc6edcf8d01f99ff52762e820b03cc`](https://github.com/Wisdoverse/novelworld/tree/87f923c632fc6edcf8d01f99ff52762e820b03cc).
Compare the linked source and regression tests with this revision when
changing a modeled decision. Update the proof and its regression witness
together. Revert the models and this guide together.

## Canon chunk recovery

[Novel checks the exact checkpoint key and source](https://github.com/Wisdoverse/novelworld/blob/87f923c632fc6edcf8d01f99ff52762e820b03cc/services/novel-service/src/infrastructure/persistence/canon_story_model_pg_repo.rs#L96-L122).
[Extraction uses one parse and character validation path for both inputs](https://github.com/Wisdoverse/novelworld/blob/13c7160cb078b137ef1545698903d379930ae194/services/novel-service/src/application/handlers/mod.rs#L2877-L3001).
`CatalogCheckpoint` models a single chunk after admission and a successful
lookup. A candidate represents parsed evidence after repair. The parser's
other shape and evidence checks are summarized in `shapeValid`. Canonical
character keys must be distinct. Event reference tokens stand for resolved
owners, with unknown or ambiguous references omitted and repeats removed.
A current, accepted checkpoint bypasses generation. An invalid checkpoint
starts the same three-call path as a miss. Save represents reaching the save
request. Serialization, fencing, and repository errors have separate checks.

`first_accepted_iff` characterizes a save by a rejected-only prefix shorter
than the call allowance, the accepted response, and the exact unread suffix.
A transport error stops generation. Three rejections leave the fourth reply
unread. The model captures application calls. The #1094 handler checks also
compare exact prompts, remaining import budget, and wrapped errors on mixed
syntax, shape, evidence, and transport histories. The matrix retains all
three evidence payloads and their original combinations. It checks each
correction against the original prompt and the immediately preceding reason.
Physical transport retries and import-wide dispatch accounting occur in
other layers.

```sh
cargo test --locked -p novel-service --lib canon_chunk_
cargo test --locked -p novel-service --lib canon_scan_restores_source_order_after_unordered_checkpoints
cargo test --locked -p integration-tests --test repository_contracts canon_current_checkpoint_recovery_replaces_invalid_evidence_and_resumes
cargo test --locked -p integration-tests --test repository_contracts canon_prompt_upgrade_keeps_existing_canon_and_ignores_old_checkpoints
```

The unit prefix selects
`canon_chunk_accepts_verbatim_response_within_three_dispatches`,
`canon_chunk_stops_after_three_rejections` and
`canon_chunk_stops_on_provider_failure`.

## Character keys and prompt positions

[The merge index and scan](https://github.com/Wisdoverse/novelworld/blob/87f923c632fc6edcf8d01f99ff52762e820b03cc/services/novel-service/src/domain/services/character_extractor.rs#L628-L753)
use keys formed by splitting on Rust Unicode whitespace, joining with one
ASCII space and lowercasing.
[Canon uses these keys for character references](https://github.com/Wisdoverse/novelworld/blob/87f923c632fc6edcf8d01f99ff52762e820b03cc/services/novel-service/src/domain/services/canon_story_extractor.rs#L761-L805)
and [prompt alias deduplication](https://github.com/Wisdoverse/novelworld/blob/87f923c632fc6edcf8d01f99ff52762e820b03cc/services/novel-service/src/domain/services/canon_story_extractor.rs#L309-L334).
`CatalogAliases` uses equality-preserving codes for keys. For example,
`"Fresh  Key"` and `" fresh key "` have the same key. Canonical mappings
win before aliases. Repeating an alias for one owner preserves uniqueness.
Conflicting owners make that alias ambiguous under all subsequent additions
to the same index. Relationship resolution on a truncated cast can rebuild
the candidate set, which can remove an owner. Prompt deduplication applies
within each character row, seeded with that character's canonical key.
Equivalent names can still supply different lexical source spellings.
[Profile merging](https://github.com/Wisdoverse/novelworld/blob/87f923c632fc6edcf8d01f99ff52762e820b03cc/services/novel-service/src/domain/services/character_extractor.rs#L832-L872)
fills empty optional fields and preserves populated fields. Role ranking and
first appearance have their own rules. The indexed lookup proof is tracked
separately by #873.

The retained-alias law `retained_alias_agreement` takes the nonempty list of
claims for one normalized key after truncation. Without a canonical match,
all retained claims must agree. Removing one of two owners can make an alias
usable. The merge and lexical witnesses use the character extractor at
[`ce1556350d7b147937658766f9284ee0f93478f4`](https://github.com/Wisdoverse/novelworld/blob/ce1556350d7b147937658766f9284ee0f93478f4/services/novel-service/src/domain/services/character_extractor.rs#L705-L863).
[Lexical source matching](https://github.com/Wisdoverse/novelworld/blob/ce1556350d7b147937658766f9284ee0f93478f4/services/novel-service/src/domain/services/character_extractor.rs#L901-L975)
checks the source spelling separately. The local Rust cases
check actual profile and relationship ranking, lexical evidence and Canon IDs.
The Lean model assumes routed retained owners and does not model storage or liveness.

```sh
cargo test --locked -p novel-service --lib repeated_alias_identities_fit_the_canon_prompt
cargo test --locked -p novel-service --lib large_cast_keeps_profile_evidence_and_resolves_only_retained_relationships
cargo test --locked -p novel-service --lib normalized_relationship_endpoints_prefer_canonical_names_and_unique_aliases
cargo test --locked -p novel-service --lib merged_name_variants_resolve_to_one_character_in_canon
cargo test --locked -p novel-service --lib prompt_example_names_are_grounded_only_when_present_in_source
```

[#1146](https://github.com/Wisdoverse/novelworld/issues/1146) shares the two-pass
map builder between reference cleanup and assembly. In the
[Canon extractor](../../services/novel-service/src/domain/services/canon_story_extractor.rs),
`character_reference_resolver` compares exact raw names and `assemble_model`
compares UUIDs. Distinct names with one UUID can conflict for cleanup and
agree for assembly. `projected_lookup_agrees` models canonical precedence
over any alias claims. `projected_alias_agreement` gives the condition for
retaining an alias for either owner type.

In [the import handler](../../services/novel-service/src/application/handlers/mod.rs),
`complete_canon_async` creates a resolver for one attempt. A valid parsed
checkpoint or reply forces the fixed cast's map. Later valid parses reuse
the map or its first duplicate-name error. `cached_scan_exact` preserves
the ordered result of each parse and cleanup, with one construction if any
parse succeeds and zero otherwise. The proof assumes a fixed immutable
cast, a deterministic build result and supplied parser outcomes. Its order
is the order presented to the resolver. Rust's lazy primitive supplies
thread-safe initialization. Parser internals, hash maps, allocation and
future completion schedules are outside the model.

```sh
cargo test --locked -p novel-service --lib character_references_are_canonicalized_or_dropped
cargo test --locked -p novel-service --lib duplicate_canonical_character_names_preserve_first_error_and_input
cargo test --locked -p novel-service --lib canon_scan_restores_source_order_after_unordered_checkpoints
cargo test --locked -p integration-tests --test repository_contracts canon_current_checkpoint_recovery_replaces_invalid_evidence_and_resumes -- --exact
```

## Book clues

[BookClues](https://github.com/Wisdoverse/novelworld/blob/87f923c632fc6edcf8d01f99ff52762e820b03cc/services/novel-service/src/domain/services/series_matching.rs#L9-L77)
considers locations and factions. `nameAllowed` bundles the raw name size
and control checks and the trimmed nonempty check. Both projections need a
literal, case-sensitive occurrence of the raw name inside a persisted
citation excerpt. The chapter-one list requires every citation to be from
chapter one. Codes preserve ordering and equality of the trimmed stored
names. The model sorts unique accepted keys and takes the lowest six. This
is the result specification for the source's incremental greatest-key
eviction. Private matching keeps all accepted names through 256 and returns
no private list on overflow.

[The repository chooses one latest row per book](https://github.com/Wisdoverse/novelworld/blob/87f923c632fc6edcf8d01f99ff52762e820b03cc/services/novel-service/src/infrastructure/persistence/canon_story_model_pg_repo.rs#L231-L254)
before [decoding it](https://github.com/Wisdoverse/novelworld/blob/87f923c632fc6edcf8d01f99ff52762e820b03cc/services/novel-service/src/infrastructure/persistence/canon_story_model_pg_repo.rs#L530-L543).
The model assumes observations for one book with distinct versions. A
missing row produces default clues. An existing model with no eligible
names produces an empty private list. A malformed winning row errors even
when an older valid row exists. The examples distinguish these outcomes and
use a seventh unique key arriving late enough to displace an earlier one.

```sh
cargo test --locked -p novel-service --lib whole_book_names_stay_private_and_require_the_name_in_a_source_excerpt
```

At source pin `ce1556350d7b147937658766f9284ee0f93478f4`,
`take_insert_take` proves that discarding the tail before another ordered
insertion preserves the final prefix. `bounded_names_eq_take` lifts this
to every bound in the recursive input direction of `uniqueNames`. The
six-name public projection uses this law. The separate private overflow
law still rejects more than 256 distinct names. The model assumes stable
keys that preserve equality and the sort order of trimmed names.

The local selector above checks both entity catalogs, literal matching
before trimming, the length boundary, and duplicate private clues.
The disposable PostgreSQL selector below checks all 85 ordered requests
of up to three existing novel IDs, with 40 successful reads and 45
malformed-winner errors. It covers the actual repository and requires
the migrated PostgreSQL and Redis fixture in [Contributing](../../CONTRIBUTING.md).

```sh
cargo test --locked -p integration-tests --test repository_contracts private_series_rules_preserve_provenance_budget_and_erasure -- --exact --test-threads=1
```

## Lore backfill

[Migration 0007](https://github.com/Wisdoverse/novelworld/blob/87f923c632fc6edcf8d01f99ff52762e820b03cc/infra/postgres/migrations/0007_chapter_lore_search.sql#L23-L39)
gates on absence of any chunk. `CatalogLore` models a chapter's source as
a list of PostgreSQL characters and assumes the source and rows are fixed
between replays except for the modeled inserts. Starts are one-based, with
stride 1,050 and a maximum length of 1,200 characters. Adjacent full
windows overlap by 150. The last slice ends within the source, and empty
or space-only slices are discarded by the default `btrim`. Any existing
chunk preserves all rows, including stale or partial sets. Structural
idempotence concerns index and content for a single chapter. PostgreSQL
constraints, locks, row identities and concurrent writers require the real
migration test.

```sh
cargo test --locked -p integration-tests --test legacy_migration lore_migration_backfills_only_chapters_without_chunks
```

See [LoreWriter.md](LoreWriter.md) for the runtime writer's window rules and
examples where the backfill emits different pieces.

## Proof controls

| Fault in a disposable model copy | Check that rejects it |
| --- | --- |
| Allow a fourth validation call | The rejected checkpoint with three failed replies and a good unread fourth reply |
| Consume a reply after accepting or choose a later successful reply | The stale checkpoint with two distinct successful replies and the second still unread |
| Allow a new alias claim to clear ambiguity | `conflict_survives_insertions` |
| Accept a later-chapter or unattested name in chapter one | The mixed-evidence example |
| Fall back to an older row when the latest is malformed | The three row-outcome example |
| Replace chapters that have any existing chunk | `any_row_blocks_repair` |

These proofs cover the stated local decision models. They do not establish
live provider behavior, SQL execution, privacy of an entire request path,
or deployment behavior.
