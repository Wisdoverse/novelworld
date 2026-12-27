# Character scan parts and rendered source blocks

The source sync revision is `0f50f50428a7d328b7ec62209a58e347d9f0a8b7`.
Run `bash tools/lean/check.sh` from the repository root with the pinned
[Lean 4.37.1 toolchain](./lean-toolchain) on `PATH`. Recheck the source mapping
before advancing the revision. To audit dependencies, run `#print axioms` on
each named theorem in a scratch copy.

## Overlapping windows

[PartsWindows.lean](./PartsWindows.lean) follows `split_at_utf8_boundaries`
in the [character extractor](../../services/novel-service/src/domain/services/character_extractor.rs).
The model treats each scalar as an ordered element with a trusted UTF-8 width
from one to four bytes. It picks the largest boundary within the byte cap.
A scalar at the next boundary would exceed the cap. This floor can differ
from rounding to the nearest boundary.

An unfinished window asks to reread `min(256, payload_limit / 4)` bytes.
When the requested start lands inside a scalar, the next start rounds up to
the first boundary at or after it. This drops at most three reread bytes.
The proof shows forward progress and no holes for payload limits of at least
five bytes. Each emitted window respects its payload limit. The complete scan
retains the first and final source endpoints and covers every source position.
An empty chapter supplies one empty window for its chapter label.

The overlap bound concerns adjacent windows. A name crossing the cut can be
absent from both windows if its span is longer than the actual overlap.
The example uses a name at positions 8 to 13 across windows 0 to 12 and
9 to 20, with exclusive end positions. The non-overlap Canon scan has its
own model and coverage argument.

`ScanChunk::split` halves a chunk with multiple parts by part count. The two
nonempty lists keep the original parts and their order. A single part of at
most 1,500 bytes stops. A longer part splits at the floor of its byte midpoint
and rounds the start of the right side up after requesting 256 bytes of overlap.
The proof retains both source endpoints. Removing the reread prefix from the
right side reconstructs the original source with the left side.

## Rendered source block

[PartsBlocks.lean](./PartsBlocks.lean) follows `visit_scan_parts`,
`count_scan_chunks`, `build_scan_plan`, and `ScanChunk::render`. The model
accounts for ten fixed bytes in `Chapter <number>:\n` plus one to eleven
bytes for the signed decimal `i32` chapter number. This leaves at least
23,979 bytes for source text in every part. The renderer puts a two-byte
separator between parts in the same block. It adds no trailing separator.

The proofs count labels, source bytes, and separators in the rendered
block. The count consumer matches the construction consumer. The blocks
preserve all parts in order, and every rendered block fits the 24,000-byte
cap when its input parts fit their payload limits. The window model proves
that fit for emitted slices. The exact-fit witness retains both chapter
labels in one block. One more byte starts a new block. An empty chapter still
contributes its label.

The model assumes the platform UTF-8 width and decimal formatting rules and
integer arithmetic in Rust's range. The cap applies to the rendered source
block. The full extraction prompt adds title, rules, and instructions. The
proof does not give a provider token bound or establish recognition quality,
service I/O, concurrency, observability, or runtime behavior.

## Executable source checks

```bash
cargo test --locked -p novel-service --lib scan_count_and_render_preserve_headers_separators_and_utf8_overlap
cargo test --locked -p novel-service --lib scan_plan_covers_every_chunk_and_keeps_the_endpoints
cargo test --locked -p novel-service --lib split_scan_preserves_chapter_labels_and_utf8_source
cargo test --locked -p novel-service --lib scan_overlap_does_not_split_a_character_name_out_of_every_chunk
```
