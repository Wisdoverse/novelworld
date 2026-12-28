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
