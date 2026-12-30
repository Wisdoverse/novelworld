# Canon event group boundaries

[EventGroups.lean](EventGroups.lean) models the Canon event grouping gate at
`974fe5914a2478a370a7d912cf42926cbf60941c`. The
[prompt builder](https://github.com/Wisdoverse/novelworld/blob/974fe5914a2478a370a7d912cf42926cbf60941c/services/novel-service/src/domain/services/canon_story_extractor.rs#L392-L447)
assigns global indexes by adding each chunk's event count to the offset. The
[parser and application entry](https://github.com/Wisdoverse/novelworld/blob/974fe5914a2478a370a7d912cf42926cbf60941c/services/novel-service/src/domain/services/canon_story_extractor.rs#L449-L491)
check the nonempty, in-range and increasing indexes before the
[chunk gate](https://github.com/Wisdoverse/novelworld/blob/974fe5914a2478a370a7d912cf42926cbf60941c/services/novel-service/src/domain/services/canon_story_extractor.rs#L627-L645).
The [import handler](https://github.com/Wisdoverse/novelworld/blob/974fe5914a2478a370a7d912cf42926cbf60941c/services/novel-service/src/application/handlers/mod.rs#L2923-L3049)
restores source order, passes checkpoints through the parser, and goes directly
to assembly with the original candidates when prompt construction returns `None`.

For arbitrary finite chunk sizes, `accepts_iff_local` proves that a valid
nonempty increasing group passes the gate exactly when every member lies in
one ordered half-open chunk interval. Empty chunks consume no indexes. With
sizes `[0, 2, 0, 1]`, `[0, 1]` stays in the second chunk and `[1, 2]` crosses
into the last chunk. An inclusive upper bound for a member admits the latter.
The model assumes decoded indexes, source order, a valid first index, later
indexes strictly greater than it and machine additions that fit. It checks
one group's locality. JSON, global order between groups, prompt bytes,
composition, checkpoint I/O and extraction quality remain outside the proof.

The Rust tests check all 125 three-chunk layouts, all 2,250 increasing pairs
and both ASCII and multibyte prompts at 15,999, 16,000 and 16,001 encoded bytes.
Revert these tests and the proof together. Run the focused checks with Lean
4.37.1.

```sh
lean -j1 -DwarningAsError=true tools/lean/EventGroups.lean
cargo test --locked -p novel-service --lib domain::services::canon_story_extractor::tests::event_selection_preserves_every_three_chunk_layout_and_group_boundary -- --exact
cargo test --locked -p novel-service --lib domain::services::canon_story_extractor::tests::event_selection_skips_an_unbounded_candidate_prompt_without_dropping_events -- --exact
```

## Prompt size precheck

The precheck in `build_event_selection_prompt` sums event counts across
chunks. Each emitted candidate has eight ASCII keys. The names occupy 76
bytes, and two quotes plus a colon per name add 24 bytes. Values and all
outer prompt text can only add bytes. Under that lower bound,
`prompt_byte_gate` proves that rejecting counts above 160 preserves
acceptance. The exact byte check still decides whether smaller inputs fit.
The model assumes finite counts and that machine additions fit.

Run the additional Rust check to tie the bound to production JSON and verify
that two events can fit even when the input has 161 chunks.

```sh
cargo test --locked -p novel-service --lib domain::services::canon_story_extractor::tests::event_selection_count_bound_uses_emitted_keys_and_counts_events -- --exact
```
