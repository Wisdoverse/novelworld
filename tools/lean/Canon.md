# Canon scan and chapter evidence

The source sync revision is `a8e4da0e9c1cd5c63af3a34e65551b2e793b2302`.
Run `bash tools/lean/check.sh` from the repository root with the pinned
[Lean 4.37.1 toolchain](./lean-toolchain) on `PATH`. Recheck the source mapping
before advancing the revision. To audit dependencies, run `#print axioms` on
each named theorem in a scratch copy.

## Canon scan

[CanonScan.lean](./CanonScan.lean) follows `visit_scan_chunks`, `split_source`,
`count_scan_chunks`, and `build_scan_plan` in the
[Canon extractor](../../services/novel-service/src/domain/services/canon_story_extractor.rs).
The extractor requires at least one chapter, chapter numbers starting at one
with no gaps, and nonempty content. The scanner uses a 16,000-byte limit. It
backs up from the hard limit to the last complete UTF-8 scalar. When the
hard limit falls before the source end, it prefers the last allowed
punctuation whose end reaches `3 * fitted_bytes / 4`, rounded down.

The model represents a scalar by its trusted width from one to four bytes
and its punctuation classification. It proves progress for budgets of at
least four bytes. Ordered chunks reconstruct the original list, with no
missing or repeated positions. Every chunk stays within the byte limit.
The plan numbers chunks from zero within each chapter and marks only its
last chunk as final. Byte arithmetic assumes inputs in Rust's integer range.
The cutoff witness selects punctuation exactly on the inclusive boundary.

### Concurrent completion order

`restore_scan_order` in [CanonScan.lean](./CanonScan.lean) follows
[the Novel Canon application path at 6083bc70](https://github.com/Wisdoverse/novelworld/blob/6083bc70b58dc56009f262a910fa3127bb7eba5e/services/novel-service/src/application/handlers/mod.rs#L2888-L3023).
It assumes immutable payloads, distinct positions, complete delivery, and
a sort that preserves the tagged values and orders by position. Those
conditions recover the source sequence. Sorting only by chapter can keep
the wrong order within a chapter even when the last chunk stays last.

Run `cargo test --locked -p novel-service --lib canon_scan_restores_source_order_after_unordered_checkpoints`.
The test holds chunk replies and checks checkpoint delivery, grouping order,
and assembled event IDs, summaries and citations. It exercises synthetic
ports and assumes successful extraction. It does not measure scheduler
behavior, PostgreSQL durability or extraction quality.

## Chapter write batches

[CanonBatch.lean](./CanonBatch.lean) follows `Batch::new`, `Batch::push`,
`chapter_row`, and `chapter_chunk_rows` in the
[chapter repository](../../services/novel-service/src/infrastructure/persistence/chapter_pg_repo.rs).
The proof applies to arbitrary row lists and a positive row limit. It keeps
input order and applies the row cap and the byte cap to every nonempty
statement. A row above the byte cap forms a singleton. The model assumes
that header costs fit the configured budget and byte sums fit Rust's
integer range.

A chapter batch caps at 128 rows and counts 200 bytes for ten PostgreSQL
binary array headers. A chunk batch caps at 512 rows and counts 80 bytes for
four headers. Both use a 1,048,576-byte budget before subtracting headers.
Each element contributes a four-byte length field. The model adds the fixed
fields and UTF-8 text bytes. The two-row witness fits only if headers are
incorrectly omitted.

## Optional references

[CanonReferences.lean](./CanonReferences.lean) models `resolve_name` in the
[Canon extractor](../../services/novel-service/src/domain/services/canon_story_extractor.rs).
At baseline `8cc5890e128aa324f98491318841c63f1f28a676`, the fallback collects
all matching keys. The bounded resolver has SHA-256
`835d979bfa7afc1027a077111cd369d696074099b4264f5ad3d6a8b622e48a7c`,
computed from the function declaration through its closing brace and newline.
The model assumes exact lookup of a normalized key and one hit per catalog
key where either normalized name contains the other. The Rust tests check
whitespace, case, both containment directions, and separate catalogs.

For every finite hit list, the first two hits suffice. An exact match
takes priority. Two hits are ambiguous even when they carry the same ID.
Changing `take 2` to `take 1` breaks the equivalence and ambiguity theorems.
Assembly resolves locations and factions against separate whole-book catalogs.
Events preserve the order and repetitions of resolved IDs. Model validation
rejects repeated IDs. Ending states keep the last value per ID. Evidence
from unresolved states still contributes to the ending.

Run `cargo test --locked -p novel-service --lib optional_reference` to check
the generated catalogs. The #990 evidence patch adds a two-chapter case
that parses, assembles, and validates both namespaces. Lean checks the
selection law after matching.

## Character mentions

[CanonMentions.lean](./CanonMentions.lean) follows `source_name_offset` and
`find_first_appearance` in the
[character extractor](../../services/novel-service/src/domain/services/character_extractor.rs).
The search advances from each match by one scalar. The model checks every
scalar start and proves that an overlapping match is considered. It also
proves that the limited byte window contains every covering longer match.
For a mention `[start, end)` and a longer spelling of width `w`, the window
starts at `end - w`, saturating at zero. It ends at the earlier of
`start + w` and the end of the source. The proof assumes byte matches of a
valid UTF-8 spelling start at scalar boundaries.

ASCII names use ASCII folding and reject adjacent ASCII letters, digits,
or underscores. A single non-ASCII scalar cannot prove a chapter mention.
The overlap witness matches the second `张张` inside `甲张张张` at byte 6,
after the longer `甲张张` covers the first occurrence. First appearance
prefers a canonical mention and uses the earliest eligible alias only on a
miss. The [reader handler](../../services/novel-service/src/application/handlers/mod.rs)
requires canonical-name chapter evidence for the partial view. The complete
view requires a valid record, known appearance, exact Ready progress, and a
valid world summary. Alias appearance alone cannot authorize a partial view.

[#1132](https://github.com/Wisdoverse/novelworld/issues/1132) reuses the
caller's chapter map in the [reader handler](../../services/novel-service/src/application/handlers/mod.rs).
The helper can skip collecting names when that map is empty because a match
requires a chapter from the same map. The model takes the selected source
after chapter lookup and validation. Match equality preserves the evidence
bit used by visibility. Progress, ownership, persona and identity validation
run in their existing order. With any source chapter, retain all names and
trimmed aliases across the cast. The future alias `Lady Alice` masks the
first occurrence of `Alice`, leaving byte 12 as the first valid match.
The fixture uses source sync `ab24570133faf6bef5fad78583e95429b7d5ff2f`.

The offline application comparison used a 33-character cast and four repeats
of 20 method and evidence combinations, with identical fixture timestamps.
All serialized results, typed errors and repository read sequences matched.
For complete readers, character list went from 831 allocation requests and
68,493 requested bytes to 825 and 64,113. Character detail went from 421
requests and 21,358 bytes to 415 and 16,978. Character-bound progress went
from 397 requests and 20,874 bytes to 391 and 16,494. Each complete case
went from 67 collected name entries to zero. Nonempty partial evidence
and self progress had unchanged allocation counts. The probe counts
requests and requested bytes, including reallocations, inside application
calls using local repositories. Fixture construction and result
serialization are outside the measurement. It measures neither retained
heap nor request latency.

## Cast first appearances

[CastLookup](CastLookup.md) covers the order of the batch canonical pass and
the alias fallback used by import and live H1 evaluation.

## Source rows and translation

[CanonRows.lean](./CanonRows.lean) follows `source_chapters_for` and
`is_predominantly_chinese` in the reader handler. A returned chapter map can
contain only rows for the requested novel and chapter numbers. Each chapter
number can occur once. The result can omit a requested chapter. The empty
request returns an empty map before querying. Database execution and the
caller's separate completeness checks remain outside this model.
For a nonempty request, those row checks also suffice for acceptance.
Permuting the rows preserves acceptance. The model preserves input list
order while Rust returns a map keyed by chapter number.
[`source_chapters_for` at 70cc8d8d](https://github.com/Wisdoverse/novelworld/blob/70cc8d8d69a06e9c71f4251f381a1b38b0192ff5/services/novel-service/src/application/handlers/mod.rs#L3818-L3843)
was checked for this source-row correspondence.

The translation shortcut requires positive Han count and at least two Han
counts per three letters. It requires strictly fewer than one Kana count
per twenty letters. The denominator uses the platform's alphabetic scalar
classification, including alphabetic Roman numerals. Han and Kana counts
use their code-point ranges independently of the letter classification.
The witnesses exercise equality on both thresholds. The model covers the
arithmetic on classified inputs and assumes counts fit Rust's integer range.

The model proves permutation invariance and disjoint Han and Kana ranges.
The following four prefixes distinguish all six possible local classes.
The columns record whether the model skips translation after appending
one scalar. The test for injectivity ranges over all three Boolean fields
and excludes only simultaneous Han and Kana.

| Alphabetic | Han | Kana | Empty | A | 中中 | 14 Han, 7 ASCII letters |
| --- | --- | --- | --- | --- | --- | --- |
| No | No | No | No | No | Yes | Yes |
| No | No | Yes | No | No | No | Yes |
| No | Yes | No | No | Yes | Yes | Yes |
| Yes | No | No | No | No | Yes | No |
| Yes | No | Yes | No | No | No | No |
| Yes | Yes | No | Yes | No | Yes | Yes |

At the last prefix, 14 Han among 21 letters exactly meets the Han
threshold. One extra alphabetic scalar can break that threshold.
One Kana still satisfies the Kana threshold at 21 letters, but the
two-Han prefix does not admit a Kana. The empty and ASCII prefixes
distinguish the two Han classes. The Lean proof uses unbounded counts.
The runtime's bounded strings keep counts and their products in range.

At source pin `974fe5914a2478a370a7d912cf42926cbf60941c`, replaying the
[Novel classifier](https://github.com/Wisdoverse/novelworld/blob/974fe5914a2478a370a7d912cf42926cbf60941c/services/novel-service/src/application/handlers/mod.rs#L893-L909)
and [reader classifier](https://github.com/Wisdoverse/novelworld/blob/974fe5914a2478a370a7d912cf42926cbf60941c/frontend/src/features/chapter-translation/model/useChapterTranslation.ts#L19-L37)
over every Unicode scalar gave identical four-probe tables. Rust 1.95.0
reported Unicode 17.0.0, and Node 24.24.0 reported Unicode 17.0.
Excluding surrogates, each table has 1,112,064 bytes and SHA-256
`e788710efb0d51d83056477405c2138c49ef174667ad79c85689c9eb6abf25a7`.
Bits 3 through 0 of each byte store the four probe results in order.
Bits 7 through 4 are zero. The Rust handler selector below separately
checks 2,709 count triples, exact source and ready bytes, and repeat
behavior with local doubles.

For a proof control, remove the empty prefix in a scratch copy.
Alphabetic Han and the class counted by none of the three flags then
collide. Relaxing the Kana inequality also fails the boundary witness.
Issue [#945](https://github.com/Wisdoverse/novelworld/issues/945) records
the runnable scalar comparison and observed toolchain versions.

## Executable source checks

```bash
cargo test --locked -p novel-service --lib scan_count_and_owned_chunks_match_the_punctuation_cutoff
cargo test --locked -p novel-service --lib scan_plan_covers_every_source_byte_once_in_order
cargo test --locked -p novel-service --lib scan_count_reports_the_same_invalid_chapters_as_the_owned_plan
cargo test --locked -p novel-service --lib batches_flush_at_the_row_limits_and_keep_row_order
cargo test --locked -p novel-service --lib batch_byte_limits_include_every_array_header
cargo test --locked -p novel-service --lib source_name_offsets_match_the_lexical_definition_for_overlaps
cargo test --locked -p novel-service --lib first_appearance_ignores_names_embedded_in_a_longer_alias
cargo test --locked -p novel-service --lib source_proof_rejects_alias_only_and_longer_alias_mentions
cargo test --locked -p novel-service --lib full_persona_requires_ready_final_progress_and_rewind_redacts_again
cargo test --locked -p novel-service --lib source_chapter_batch_omits_missing_rows_and_rejects_bad_results
cargo test --locked -p novel-service --lib translation_counts_alphabetic_roman_numerals_at_the_han_boundary
cargo test --locked -p novel-service --lib chinese_source_returns_unchanged_without_a_claim_or_provider_call
```

The proofs do not establish platform UTF-8 classification, PostgreSQL
bind encoding or transaction behavior, database completeness, or recognition
quality.

## Quotation repair

[QuoteRepair.lean](./QuoteRepair.lean) follows `parse_chunk`,
`validate_chunk`, and `repair_nonliteral` in the
[Canon extractor](../../services/novel-service/src/domain/services/canon_story_extractor.rs).
Issue #954 owns the parser performance experiment.
The extractor's SHA-256 through the line before its test module is
`f2b9d464b004863157703dea5ba17e489b003f42e3cb9f8256e0ce0a15cc85bb`.
`reuse_projection` applies to any two consecutive lists of queries over
one source. It gives the same ordered results as applying the same matcher
with a fresh projection for each query. `first_error_after_repair` gives
the same earliest error for eager repair and repair at validation time,
when each check depends only on its own repaired field and the order stays
the same. `original_span` proves that a contiguous range of source scalars
determines an in-bounds interval that returns the original bytes. The model
assumes Rust's UTF-8 decoder supplies the original bytes for each scalar.
`normalized_prefix_index` identifies the same hit at the byte boundary in
the normalized string and at the scalar index in its entries. The decoder
must recover the kept scalars from that byte prefix. The witness with
`界` shows why a three-byte prefix advances only one entry. The
`normalization_loses_original_bytes` witness retains the comma between two
matched characters in the source span.

Run `lean -DwarningAsError=true tools/lean/QuoteRepair.lean`. The
`evidence_repair_agrees_with_bounded_oracle` and
`chunk_parser_repairs_all_evidence_fields_against_oracle` tests check actual
matching, including first-hit and partial tie order, mixed-width UTF-8,
and the parsed reply. `chunk_parser_preserves_first_rejection_with_multiple_faults`
checks validation order when multiple checks would fail. The proof abstracts
over the decoder, search algorithm, and parser checks.

## Account export confidence

[CanonExport.lean](./CanonExport.lean) models the confidence aggregation in
the [Novel export query](../../services/novel-service/src/infrastructure/persistence/account_export.rs)
under issue #1031. The fact sections follow
[`CanonStoryContent` at 5bd4712](https://github.com/Wisdoverse/novelworld/blob/5bd4712069b76c05fd2b655e9c7e9d75a1e4e9db/services/novel-service/src/domain/entities/canon_story_model.rs#L23-L34).
`label_canon_iff` requires schema v1, no recursive low-confidence veto,
a nonempty list, and a passing confidence flag on every flattened item.
The SQL maps malformed sections to a failing item, and omitted sections and
empty arrays contribute none. `reported_confidence_required` models SQL
`COALESCE` by mapping missing evidence to false. Dropping missing evidence
would incorrectly accept a pair with one passing fact and one missing fact.
The proof assumes the JSON traversal and
numeric comparison supply those flags. It does not validate extraction
quality or SQL execution.

Run `lean -DwarningAsError=true tools/lean/CanonExport.lean`.
The PostgreSQL selector
`production_account_exports_are_complete_scoped_deterministic_and_secret_free`
in `cargo test --locked -p integration-tests --test account_export`
exercises JSON types, decimal boundaries, section shapes, and unchanged
export data.
