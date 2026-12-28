# Cast first appearances

The [character extractor at the source baseline](https://github.com/Wisdoverse/novelworld/blob/96c680d0266740bd99494a847a29bf2a68f5f283/services/novel-service/src/domain/services/character_extractor.rs#L880-L978)
searches for the canonical spelling before aliases. Batch lookup visits
chapters in slice order and keeps the first result for each cast position.
Each still-unresolved record searches its eligible aliases separately. The
smallest chapter number among those first alias hits wins.

`chapter_pass_matches_per_name` proves that choosing the first hit per
position in the chapter pass agrees with a separate scan for that position.
The witness preserves a canonical hit at chapter nine over a later
canonical match with a lower chapter number and over lower-numbered alias hits.
The model assumes each lexical decision. The Rust oracle checks matching,
ASCII folding, mixed scripts, overlap, and UTF-8 boundaries. The H1 test
exercises live-path conversion with synthetic input and verifies chapter
writeback for relationship provenance. Recorded evaluation bypasses that
conversion.

Rerun these checks when name matching, chapter traversal, or alias priority
changes.

```sh
lean -j1 -DwarningAsError=true tools/lean/CastLookup.lean
cargo test --locked -p novel-service --lib batch_appearances_match_lexical_definition_in_slice_order
cargo test --locked -p h1-eval live_cast_lookup_writes_verified_chapters_back_by_position
```
