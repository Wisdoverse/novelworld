# Chapter splitting

The [#1155](https://github.com/Wisdoverse/novelworld/issues/1155) parser is
Git blob `f8c80466af3ccf9dc046f1ca95a61b9e68029dbc` against base
`11f144eed76ae7878b86282963384b84c7796c64`.
[ChapterSplit.lean](./ChapterSplit.lean) checks retained order and consecutive
numbering for any list of candidates and any retention predicate. The
[line-start guard](../../services/novel-service/src/domain/services/novel_parser.rs#L39-L55)
skips a scan if the input has no line feed. The model proves that such input
has only its initial line start. The parser needs two distinct line starts
for any heading rule to qualify. For rules with a fixed literal marker, two
disjoint heading matches also require two occurrences of that marker. Lean
checks the count bound for arbitrary matching spans and surrounding text.

At
[`split_by_matches`](../../services/novel-service/src/domain/services/novel_parser.rs#L61-L89),
the predicate retains trimmed sections strictly longer than 100 Unicode
scalars. Each accepted candidate receives the next number, starting at one.
`borrowed_cutoff` proves that more than 400 encoded bytes or a scalar at
zero-based index 100 gives the same decision. It assumes each scalar
occupies at most four bytes. `windows_eq_adjacent` pairs each match start
with the next start or the end of the input. `headingRule_wins_iff_two`
checks that two matches suffice even when every section is discarded.

At [`split_by_length`](../../services/novel-service/src/domain/services/novel_parser.rs#L91-L109),
the byte index of the scalar at zero-based index 3,000 divides the current
slice into a prefix and suffix. If that scalar is absent, the prefix takes
the entire remaining slice. The model takes and drops the same positive
number of scalars. It proves that flattening the resulting chunks
reconstructs any input and that every chunk has positive length at most the
bound.

The model assumes candidates have already been found in source order and
numbers fit Rust's integer type. It does not check regex matching, UTF-8 byte
offsets, or Rust execution. The
[retained-section property](../../services/novel-service/src/tests.rs#L97-L156),
[precedence test](../../services/novel-service/src/tests.rs#L158-L164), and
[mixed-width fallback property](../../services/novel-service/src/tests.rs#L166-L200)
exercise the public parser. An
[ASCII fallback test](../../services/novel-service/src/tests.rs#L202-L221)
also exercises single-line and multi-line prose with one recognized heading.
The [adjacent-heading test](../../services/novel-service/src/tests.rs#L223-L234)
checks two short headings separated by a single line feed. The
[unanchored-marker test](../../services/novel-service/src/tests.rs#L236-L247)
checks that marker counts alone do not select a rule.

Recheck the model and parser properties if the parser changes retained
numbering, the retention predicate, scalar boundary selection, or suffix
advancement. Recheck the line-start and literal assumptions if a heading rule
or its match threshold changes.

Run from the repository root with the [pinned Lean toolchain](./lean-toolchain).

```bash
lean -j1 -DwarningAsError=true tools/lean/ChapterSplit.lean
cargo test --locked -p novel-service --lib tests::test_chapter_split
```

For a negative control, copy the proof file to a scratch directory and
change only the `chunks` definition to take `size - 1` scalars while
still dropping `size`. The concrete mixed-width example and the reconstruction
proof fail.
