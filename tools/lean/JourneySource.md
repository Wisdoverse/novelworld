# H4 journey source identity

Issue #972 models two checks in the
[offline journey runner at the test base](https://github.com/Wisdoverse/novelworld/blob/96c680d0266740bd99494a847a29bf2a68f5f283/tests/e2e/live_deepseek_journey.py).

`exact_stage_coverage` and `staged_rows_cover_table` identify the SQL
aggregate with a permutation of the exact turn table. The runner first
selects completed turns for one novel. The required table has 12 distinct
zero-based turn numbers. Numbers 0 through 5 carry the base prompt and
6 through 11 carry the candidate prompt. The proof accepts arbitrary
version values, including equal versions. The boundary witness uses
distinct versions and the duplicate witness shows why row count alone
does not ensure coverage.

The checkpoint model reads a sorted key list and citations from the
latest Canon only. In the witness, chapter 1 is the first key but chapter
2 is the first key with visible evidence. Citations appear in reverse
chapter order. The model leaves SQL NULL semantics, schema and version
selection, explicit error codes, and query deadlines to the executable
checks.

Run the Lean 4.37.1 file and SQLite selector from the repository root:

```bash
lean -j1 -DwarningAsError=true tools/lean/JourneySource.lean
python3 tests/e2e/diagnostic_journey_test.py \
  DiagnosticJourneyTest.test_registered_world_prompts_reject_swapped_unknown_and_wrong_stage_rows
```

With the disposable migrated PostgreSQL fixture described in
[CONTRIBUTING](../../CONTRIBUTING.md), run
`DiagnosticJourneyTest.test_player_entry_checkpoint_uses_latest_source_visible_location`
from the same test file. It executes the runner's actual queries and
covers all 16 key subsets of a four-chapter novel. These checks cover
offline source identity and visibility.
