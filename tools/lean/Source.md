# Source evidence proofs

These Lean models describe the production decisions at
`bae8237b9ea3efa5495a095880d3beb74ee6f50a`. Run each file with Lean 4.37.1
from the repository root.

```bash
for proof in SourceSpan SourceAttribution SourceDecisions; do
  lean -j1 -DwarningAsError=true "tools/lean/$proof.lean" || exit
done
```

The files use Lean's `Init` library. Compare the source links with the pin when
a covered Rust function changes. Update a proof after checking the new
decision and rerunning its positive and negative witnesses.

[Chapter repair line numbering and split coverage](RepairLines.md) have a separate source pin.

## Ordered source spans

`SourceSpan.lean` proves that choosing the earliest eligible hit at each
step attains a least legal endpoint. The proof covers missing suffixes and
excludes overlap between consecutive selected literals. The cache proof
preserves the earliest hit when a previous hit still meets a raised bound.
The endpoints of greedy suffixes cannot decrease as their starting bound
increases. The strict forward scan chooses a minimum byte span and keeps the
earliest tie. The sum of the literal byte lengths is a lower bound.

The [event group proof](EventGroups.md) covers the earlier boundary that
decides which global indexes may enter the same chunk-local composition.

The model assumes sorted, complete hit offsets from the source search and
positive literal byte lengths. The next valid first hit may overlap the
previous first hit. It cannot start inside the previous hit's first UTF-8
scalar. This premise justifies advancing by the scalar width. A separate
filter applies the scalar limit to the chosen span, with no second search.
The proof leaves UTF-8 decoding, substring search, machine-sized arithmetic,
and allocation to the Rust implementation.
[Source and executable cases](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/services/novel-service/src/domain/services/canon_story_extractor.rs#L710-L748).

In `aaaX`, advancing by two bytes misses the second start of `aa`.
The optimum is the three-byte span starting at byte one. The Rust test
extends the witness to `aaaX-aa`. The tie and mixed-width witnesses also
match the Rust cases `a1b a2b` and `a界b--a12b`.
[Ordered span tests and exhaustive oracle](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/services/novel-service/src/domain/services/canon_story_extractor.rs#L2875-L2981).

For the #960 source check at `30ee41d120b8f935d560b2c01e47ad21c703bcc8`,
`next_utf8_match_preserves_overlap` derives the gap premise from the byte
sizes of later prefixes that include the first scalar.
`full_fragment_skip_misses_utf8_hit` shows why advancing by the fragment
width misses the overlapping hit in `界界界終`.
`ordered_source_span_resumes_after_partial_utf8_match` now checks exact
byte starts and missing or overlapping suffixes for first and later
members with one- to four-byte leading scalars.

`attribution_guidance_does_not_supply_source_evidence` checks that the
prompt separates its examples from `SOURCE` and asks for the shortest
contiguous span. The parser accepts an example when its literal appears
in the supplied text. Literal support does not establish that a
prediction is true. `ending_evidence_accepts_both_key_orders_and_rejects_each_discontinuous_quote`
checks both raw JSON orders and independently varies the ending and
nested state excerpts. Each separated anchor is below the repair floor.
[Canon extraction prompt, parser, and tests at the #960 base](https://github.com/Wisdoverse/novelworld/blob/30ee41d120b8f935d560b2c01e47ad21c703bcc8/services/novel-service/src/domain/services/canon_story_extractor.rs).

## Character owners

`SourceAttribution.lean` checks the compressed absent, unique, and ambiguous
states against membership in an arbitrary owner list. Repeated occurrences of
one owner remain unique. Ambiguity is absorbing. Permuting an owner list
preserves the result. A canonical hit takes precedence. Without one, the
linear rule accepts exactly one distinct owner across the queried alias and
the canonical hits of incoming aliases.

The proof assumes fixed normalization, unique canonical keys, and stable
owner IDs while the index is live. It takes the lists of owners produced by
the lookups as input. It does not check Unicode normalization, index updates
across a sequence of merges, or the choice of retained characters.
[Linear lookup, index, and merge caller](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/services/novel-service/src/domain/services/character_extractor.rs#L631-L807).

The positive cases include canonical precedence over a conflicting alias and
repeat hits for one owner. A second distinct owner gives no resolution.
[Rust generated owner comparison](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/services/novel-service/src/domain/services/character_extractor.rs#L1538-L1574).

## Samples and relationships

`SourceDecisions.lean` checks per-chapter byte quotas for fixed chapter
selection, headers, and scalar boundaries. Lower caps cannot increase retained
prefix lengths. Equal totals under ordered caps imply equal prefix lengths
for every selected chapter. The same source and headers then retain the same
content.
[Representative sample construction](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/services/novel-service/src/domain/services/character_extractor.rs#L217-L248).

The outer summary loop dispatches its initial candidate, including when it
has zero source bytes. Only after a typed truncation does the next retained
sample need positive source bytes and a strict decrease. Equal and zero-byte
fallbacks leave the remaining candidates available. Success and other
failures stop the loop. The three limits bound the outer loop to three
dispatches. Validation retries, transport retries, and the shared import
budget have separate contracts.
[Summary loop](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/services/novel-service/src/application/handlers/mod.rs#L168-L211).

The 1,000-Han fixture retains 3,000, 3,000, and 1,986 source bytes at the
three limits. The equal middle candidate must be skipped and the smaller
final candidate dispatched. The headers-only fallback must be skipped.
[Scripted summary cases](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/services/novel-service/src/application/handlers/mod.rs#L386-L470).

Both relationship validators require valid names and type, a nonblank
description, strength between zero and one hundred, and a positive optional
first-appearance chapter. The full response also requires both normalized
endpoints to occur in its characters or aliases. A chunk can refer to an
endpoint from another chunk. The model takes the lexical checks and normalized
membership as inputs. It assumes the other response fields pass their checks.
It does not prove that an asserted chapter is source-backed.
[Full and chunk validators, then shared checks](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/services/novel-service/src/domain/services/character_extractor.rs#L493-L622).
[Cross-chunk endpoints and required fields](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/services/novel-service/src/domain/services/character_extractor.rs#L2198-L2322).

## JSON validation prompts

[ValidationPrompt.lean](./ValidationPrompt.lean) compares prompt
selection, warnings, and outcomes on a supplied trace. The stock
`validated_json` formats every correction. The new loop formats one
only when another attempt can use it. Each correction starts from
the original prompt and the previous error. The third rejection still
warns and returns its error. Dispatch effects count requests to the
budgeted adapter, including a budget stop before a provider call.
[Stock helper](https://github.com/Wisdoverse/novelworld/blob/a28b05934e0477569a60d52ee6d105cf5b2eed0e/services/novel-service/src/application/handlers/mod.rs#L123-L167)

The model takes validation, transport, and budget outcomes as inputs.
The executable comparison covers prompt bytes, typed errors, and
allocation counts. [#1196](https://github.com/Wisdoverse/novelworld/issues/1196)

```sh
cargo test --locked -p novel-service --lib application::handlers::validated_json_tests::validation_stops_after_three_rejections_with_the_original_error -- --exact
```

## H1 character cardinality

The count predicate is equivalent to assigning a distinct matched extracted
token to every matched or partial expected verdict. The proof constructs a
selection of the needed length and checks its uniqueness. Conversely,
distinct eligible tokens cannot outnumber the eligible list.

The theorem applies to arbitrary valid character verdict lists with unique
extracted tokens. An absent expected verdict consumes no slot. An unaligned
extracted verdict supplies no slot. The proof checks feasibility, so it leaves
semantic pairings, schema decoding, other rubric dimensions, and provider
quality outside its scope. The #869 parser grid adds executable evidence
against equality rejection, partial omission, absent charging, and unaligned
credit. The Lean witnesses use the same empty, partial, absent, and unaligned
cases.
[Validator and existing Rust cases](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/tools/h1-eval/src/main.rs#L2915-L3087).
[Character cardinality test](https://github.com/Wisdoverse/novelworld/blob/84e2c7f2bc565c29fe09c27b281d01f4ca3094bb/tools/h1-eval/src/main.rs#L4325-L4381).

## Document text normalization

[Document text normalization](./TextNormalization.md) describes the
newline, NUL, and blank-line laws and the document adapter tests.
