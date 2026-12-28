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

## Source rows and translation

[CanonRows.lean](./CanonRows.lean) follows `source_chapters_for` and
`is_predominantly_chinese` in the reader handler. A returned chapter map can
contain only rows for the requested novel and chapter numbers. Each chapter
number can occur once. The result can omit a requested chapter. The empty
request returns an empty map before querying. Database execution and the
caller's separate completeness checks remain outside this model.

The translation shortcut requires positive Han count and at least two Han
counts per three letters. It requires strictly fewer than one Kana count
per twenty letters. The denominator uses the platform's alphabetic scalar
classification, including alphabetic Roman numerals. Han and Kana counts
use their code-point ranges independently of the letter classification.
The witnesses exercise equality on both thresholds. The model covers the
arithmetic on classified inputs and assumes counts fit Rust's integer range.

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
