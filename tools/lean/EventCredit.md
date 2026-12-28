# Event mapping and credit

[EventCredit.lean](./EventCredit.lean) checks the decoded event-mapping rule
used by [the evaluator](../../tools/h1-eval/src/main.rs) at source revision
`84e2c7f2bc565c29fe09c27b281d01f4ca3094bb`.
The corresponding owners are `parse_judge_verdicts`,
`mapped_chronology_violations` and the event counts in `live_report`.

An absent verdict has no extracted token. Each complete or partial verdict
has one actual extracted token, and no mapped token repeats. Lean proves
these conditions are necessary and sufficient for the modeled gate over
arbitrary finite lists. Only complete verdicts add recall credit. A
well-formed mapping adds alignment credit exactly when it is complete or
partial. Chronology counts inversions over the mapped tokens in expected
sequence order. A concrete witness gets one full recall credit and one
inversion when a partial mapping precedes an earlier extracted event.

The model assumes decoding, exact expected-token coverage, fixed extracted
token membership, and valid non-event fields. For chronology, the witness
uses token numbers as extracted sequence ranks and assumes the rows are
already in expected sequence order. JSON, other rule dimensions, evaluator
thresholds and semantic truth are outside the model.

The Rust fixture tries 343 assignments across three expected and three
extracted events. Exactly 139 have distinct mapped tokens. The test checks
report arithmetic and chronology against independent counts and pairwise
comparisons. Reversing the verdict array preserves the serialized report.
Generated case payloads preserve the fixed system instructions.

```bash
lean -j1 -DwarningAsError=true tools/lean/EventCredit.lean
cargo test --locked --offline -p h1-eval -- tests::partial_event_mapping_is_valid_but_earns_no_complete_recall --exact
```

In a scratch copy, omit partial mappings from chronology. The Lean witness
and Rust matrix both fail their inversion assertion. The Rust matrix also
fails if the parser accepts token reuse or the report gives partial mappings
full recall credit.
