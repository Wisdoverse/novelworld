# Reading progress migration replay

[Migration 0002 at `ce1556350d7b147937658766f9284ee0f93478f4`](https://github.com/Wisdoverse/novelworld/blob/ce1556350d7b147937658766f9284ee0f93478f4/infra/postgres/migrations/0002_reading_progress_contract.sql#L5-L23)
checks each joined progress and novel row. Missing or null status projects
to `legacy`. The guard rejects a row unless its status is exactly `pending`,
`parsing`, or `error` or it has a chapter number in the inclusive advertised
range. Existing chapter rows cannot make a zero advertised total readable.

The model assumes the SQL join and status projection. PostgreSQL tests
exercise transaction rollback, protected reading progress and terminal import
markers across replay, including the later import-job backfill. Rerun both
checks when the status exception, chapter predicate, or replay chain changes.
Use the isolated PostgreSQL fixture documented in [CONTRIBUTING](../../CONTRIBUTING.md).

```sh
lean -j1 -DwarningAsError=true tools/lean/ProgressReplay.lean
cargo test --locked -p integration-tests --test legacy_migration full_migration_replay_preserves_incomplete_progress_and_terminal_imports -- --exact
cargo test --locked -p integration-tests --test legacy_migration progress_migration_fails_closed_for_legacy_novels_without_status -- --exact
cargo test --locked -p integration-tests --test legacy_migration -- --test-threads=1
```
