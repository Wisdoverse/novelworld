# Lore writer windows

[LoreWriter.lean](LoreWriter.lean) models the window boundaries and the stopping
rule in the [chapter writer](../../services/novel-service/src/infrastructure/persistence/chapter_pg_repo.rs).
The measurement base is `70cc8d8d69a06e9c71f4251f381a1b38b0192ff5`.
The measured candidate extraction has SHA-256
`5a95dac4eb569d2911bcae9eef121bff516549672721d84efc9f8fbfe12937a9`.
The extraction joins the two chunk constants with the code from the batch
constants through the closing brace of the `Batch` implementation, with one
trailing newline. This pins the writer and batch planner independently of test edits.

Every nonfinal window starts the next window 1,050 scalars later and carries
150 scalars of overlap. The writer stops at the first window that reaches the
end, even if trimming makes that window empty. It trims each raw slice, drops
empty results, and numbers the retained slices from zero for each chapter.
The proof gives contiguous indices for any choice of trim predicate.

The iterator checks whether the complete chapter is ASCII once. On that path a
byte is a scalar. On the other path, any suffix with at most the requested byte
count fits within that scalar count. Longer suffixes use Rust's UTF-8 scalar
iterator to find a byte boundary. The model proves the short-suffix bound for
positive scalar widths. The Rust test checks UTF-8 widths, Unicode trim, exact
row content, retained indices, chapter IDs, and row byte sizes against a scalar
reference. The proof assumes the platform decodes valid UTF-8.

[Migration 0007](../../infra/postgres/migrations/0007_chapter_lore_search.sql) has
a separate backfill rule. For 1,051 copies of `x` the writer emits one window.
SQL starts a second window at character 1,051 and emits a second piece of
length one. A tab-only input gives no writer row and one SQL row. After 1,200
spaces followed by `x`, both retain `x`, with writer index 0 and SQL index 1.
The proof's trim functions cover the space and tab examples. See
[Catalog.md](Catalog.md#lore-backfill) for the existing backfill replay model.

## Measurements

A locked release build compared exact row and batch outputs on eight input
shapes before timing. Each timing used 12 balanced alternating pairs on the
same host and CPU. Both implementations consumed all emitted rows. The
allocation check ran separately.

| Input | Row CPU speedup | Row wall speedup | CPU speedup with batching | Wall speedup with batching |
|---|---:|---:|---:|---:|
| 400 chapters and 4,001 chunks | 23.61× | 36.91× | 21.33× | 37.23× |
| 4 MiB unmarked ASCII chapter | 146.92× | 233.61× | 111.13× | 166.80× |

Values are medians of paired ratios. Warm thread CPU repeats on CPU 7 gave
25.63× for the book and 121.08× for the long input. A fresh rebuild on CPU 10
gave 20.83× and 96.30× in warm repeats. The first complete row traversals gave
19.56× and 73.50×. The long-input CPU speedup varies across the 100× target.
The slower blank-window control still improved median row CPU by 1.45× and
reached 1.61× in a repeat. The row-stream
measurement requested zero allocations for both candidate inputs. The base
requested 59,089,376 bytes for the book and 59,043,136 for the long chapter.
The planner still allocates its batches. These measurements exclude SQL,
provider time, and cold starts.

## Query ranking

[LoreRank.lean](LoreRank.lean) models the ranking input for the
[#1045 SQL trial](https://github.com/Wisdoverse/novelworld/issues/1045). The
baseline is `b01e56a81dd41f1762b2420a6a6edff79af72cf7`. The trial adds
`OFFSET 0` inside `ranked` after the chapter range restriction. The exact
SQL literal contents have SHA-256
`1302af9e3309b2455dc32587daf12a20c4805613b0ca04effbbf7d39032bbb65`.

For a fixed ordered input, pure score, and admission predicate, scoring once
before filtering gives the same ordered row/score pairs as filtering and
scoring the retained rows again. The same deterministic rank function and
limit give the same result. The examples catch an early limit and a strict
threshold that drops ties. With one evaluation for each of `n` eligible rows
and one more for each hit in the baseline plan, `n + hits ≤ 2n`.

PostgreSQL specifies no order for rows tied on both score and chapter.
A limit can select different rows at that boundary. The proof assumes pure
scoring on the same input. Actual float bits, plan shape, evaluation counts,
and latency require execution evidence.

Run `lean -j1 -DwarningAsError=true tools/lean/LoreRank.lean`.

The [#1127 scorer witness](https://github.com/Wisdoverse/novelworld/issues/1127)
uses four short chunks against source revision
`7e41bbcb27b15a02bd66f7a4bd8cc5215d802395`. With empty titles and no
match for the cleaned term `abcdefghijkl`, the maximum of whole-text
and word similarity ranks chapters 4, 2, 1, 3. Dropping whole-text
similarity sends chapter 3 in place of chapter 1 to the top three.
Dropping word similarity sends chapter 3 in place of chapter 2.
`scorer_omissions_change_strict_top_three` checks the three prefixes and
strict score order using the PostgreSQL 18.6 observations as fixed inputs.
The database selector checks exact chapter and text across 12 ceiling and
limit combinations. The witness starts at repository import and covers
rank arithmetic for these rows.

```bash
cargo test --locked -p integration-tests --test database chapter_lore_search_never_crosses_the_chapter_boundary -- --exact
```

## Executable checks

```bash
lean -j1 -DwarningAsError=true tools/lean/LoreWriter.lean
cargo test --locked -p novel-service --lib chapter_chunk_rows_match_scalar_reference
cargo test --locked -p novel-service --lib issue_690_fixture_needs_at_most_48_writer_statements
cargo test --locked -p integration-tests --test repository_contracts batched_chapter_writer_matches_the_per_row_reference
cargo test --locked -p integration-tests --test repository_contracts import_writer_failure_in_the_final_chunk_batch_rolls_back
cargo test --locked -p integration-tests --test repository_contracts replayed_chapter_replacement_is_fenced_and_replaces_legacy_rows
cargo test --locked -p integration-tests --test legacy_migration lore_migration_backfills_only_chapters_without_chunks
```

Check the integration commands on disposable PostgreSQL. In disposable proof
copies, shortening the overlap breaks the step law. Taking an extra window
after reaching the tail breaks the single-window law. Numbering before
filtering breaks contiguity. The Rust test also detects a shorter overlap or
numbering before filtering.

## Query term limit

The query change is based on `b01e56a81dd41f1762b2420a6a6edff79af72cf7`.
The fixed `lore_search_terms` function has SHA-256
`afc3e827a967c06ea602303f04bdf185f5d95afef526b19a8f4326bcb59f0e02`,
from its `fn` line through the closing brace and trailing newline.

The Rust helper checks the limit after inserting a lowercase word and after
each raw bigram. `bounded_terms_are_ordered_prefix` covers any ordered stream of
candidates. It proves that skipping duplicates and stopping at capacity returns
the first distinct candidates in order. `bounded_terms_respect_limit` proves
the length bound. The legacy example starts with 31 terms and accepts a word
and both of its bigrams for a total of 34 terms. The fixed rule accepts only
the word in that example. The model starts with candidates already generated.
The Rust oracle exercises cleaning, case conversion, raw bigrams, and duplicates.

The changed queries are those where a non-ASCII word fills the final slot and
its first bigram would add another term. These queries can retrieve different
excerpts and supply different prompt context. The proof covers term selection.

```bash
cargo test --locked -p novel-service --lib lore_search_keeps_the_first_32_distinct_candidates
cargo test --locked -p integration-tests --test database chapter_lore_search_never_crosses_the_chapter_boundary
```
