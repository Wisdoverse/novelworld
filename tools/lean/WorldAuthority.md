# Whole-event source authority

[WorldAuthority.lean](./WorldAuthority.lean) models the source authority of
[the Novel world-delta projection](../../services/novel-service/src/domain/services/canon_story_context.rs).
The SHA-256 digest of the byte span from the four spaces before
`let character_ids = catalog_index` up to `fn bounded_authority(` is
`703cc6ef61defb222274ba5afe34db4159b08cf4b5a9f72268f7bb69862e15e3`.
Recheck the model if that span, catalog visibility, or chapter bounds change.

A link fails when its ID has no visible definition. When every link resolves,
a chapter belongs to the result exactly when a linked visible definition
supplies it. Repeated definitions can each supply chapters. Repeated links
do not change membership. The event also needs nonempty, bounded own
citations strictly after the checkpoint. Each attached death needs bounded
citations and the first visible definition of its character. The model
takes deaths in their input order and assumes they have already been selected
for the event. The concrete witness distinguishes the first visible
definition from a later definition with the same ID.

The model assumes stable IDs and finite lists. It represents the authority
before sorting and deduplication. The Rust test checks normalized output,
own evidence and effect IDs. Catalog size checks, index mechanics, lexical
first-appearance evidence, repository reads, and HTTP are outside the proof.
Issue [#937](https://github.com/Wisdoverse/novelworld/issues/937) records
measurements of the pure projection.

Run the following commands from the repository root with the pinned
[Lean toolchain](./lean-toolchain).

```bash
lean -j1 -DwarningAsError=true tools/lean/WorldAuthority.lean
cargo test --locked -p novel-service --lib domain::services::canon_story_context::tests::world_delta_assembles_complete_event_authority -- --exact
```

For a negative control, reverse the character list before the lookup in
`deathAuthority` in a scratch copy. The ordered-death witness fails.
