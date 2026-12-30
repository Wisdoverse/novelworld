# Chapter repair lines

The [original repair detector](https://github.com/Wisdoverse/novelworld/blob/ce1556350d7b147937658766f9284ee0f93478f4/services/novel-service/src/domain/services/chapter_boundary_detector.rs#L54-L192)
numbers nonempty source lines and maps a model reply back to byte offsets.
The [import handler](https://github.com/Wisdoverse/novelworld/blob/ce1556350d7b147937658766f9284ee0f93478f4/services/novel-service/src/application/handlers/mod.rs#L2509-L2555)
validates replies before using them to split chapters. The
[pre-streaming detector](https://github.com/Wisdoverse/novelworld/blob/b2bd799f3c7595addf69d0408f39e7579e85fbac/services/novel-service/src/domain/services/chapter_boundary_detector.rs#L108-L169)
collected all displayed offsets on each pass. The current detector
streams those offsets and keeps at most 32 cuts plus both endpoints.
Initial prompt capacity includes 1,024 bytes of headroom and grows as
needed.

`StreamedOffsets.step_matches` assumes strictly increasing displayed
byte offsets and a cursor consistent with the last accepted line.
`finished_matches` starts at zero and uses the same short-part test
after resolving all cuts. `Whitespace.any_nonwhite_iff_trim_nonempty`
assumes the same whitespace predicate for both operations.
The separate Rust comparison checks byte offsets, scalar counts, and
error precedence on synthetic inputs. [#1202](https://github.com/Wisdoverse/novelworld/issues/1202)

`selected_starts_increase` assumes the original line starts increase
strictly. Filtering for displayed lines and selecting them in strict
display order produce nested sublists, which preserve that order.
`displayed_indices_increase` states the result for two in-range indices.
`untrimmed_partition_covers` proves that consecutive slices with the final
remainder cover the original sequence. Joining trimmed parts can lose bytes
at the cuts. The witness splits two 101-scalar ASCII lines and shows that
trimming the separating LF leaves both parts above the minimum and loses
one byte. Rust tests cover the UTF-8 bytes, trim behavior, line-number
lookup, and error order.

Rerun the proof and regression tests when the display predicate, line
mapping, split, or error rules change.

```sh
lean -j1 -DwarningAsError=true tools/lean/RepairLines.lean
cargo test --locked -p novel-service --lib repair_preserves_displayed_bytes_and_ordered_parts
cargo test --locked -p novel-service --lib repair_rejects_invalid_requests_before_short_content
```

## Consume completed repairs in chapter order

`consume_matches_lookup` assumes successful collection produced the same
split groups. The repair plan and source traversal each use distinct
chapter indices. Consuming each group once preserves the values and order
of split parts and untouched chapters. The repeated-index example shows
when consumption and lookup differ.
[Stock repair loop](https://github.com/Wisdoverse/novelworld/blob/a28b05934e0477569a60d52ee6d105cf5b2eed0e/services/novel-service/src/application/handlers/mod.rs#L2595)
and [repair plan](https://github.com/Wisdoverse/novelworld/blob/a28b05934e0477569a60d52ee6d105cf5b2eed0e/services/novel-service/src/domain/services/chapter_boundary_detector.rs#L28).

Completion order, error selection, allocation counts, and the fenced
write belong to the executable comparison in
[#1195](https://github.com/Wisdoverse/novelworld/issues/1195). Run
`boundary_repair_budget_protects_durable_chapters_and_lore_chunks` against
disposable PostgreSQL to check the write and budget behavior.
