# Memory bounds proofs

The historical source pin is `daa0addb43b6a7677f75e20d748ee8d187e41def`.
The original copied encoder for #999 is pinned at
`dfef88780b75afb6c06aea25e4d3e3fa2466a2dc`. The links below point to
the current implementation. Run the following commands with Lean 4.37.1.

```bash
for proof in MemoryBudget MemorySummary MemoryProvenance VectorLiteral; do
  lean -j1 -DwarningAsError=true "tools/lean/$proof.lean" || exit
done
```

All files import `Init` only. Check the linked functions and keep the
executable Rust regressions when updating the modeled decisions.

## Encoded budget and layer counts

`MemoryBudget.lean` models the selected candidate prefix in reverse order.
Each recursive step removes its last value or halves a lone positive scalar
count. The sum of the raw scalar counts and the number of entries decreases.
The encoded scalar count includes brackets, quotes, and separators. Each
value supplies the encoded scalar count of every raw prefix, including any
increased cost from JSON escaping. The bound assumes representable lengths,
successful string serialization, and a budget of at least two for `[]`.
The proof does not depend on a particular escape cost.
For a budget of at least four and zero encoded cost for an empty prefix,
an oversized step always reduces the work. Neither `[]` nor a singleton
empty string exceeds that budget. This is the progress condition used by
Rust. The more general model returns `[]` if a singleton reaches zero
scalars and its supplied encoder still exceeds the budget. The Rust JSON
encoder cannot reach that fallback with its 4,000-scalar budget.
The [bounded encoder](../../services/agent-service/src/domain/services/memory_manager.rs#L51)
returns the accepted JSON and its retained item count. It borrows the strings
and takes a UTF-8 byte slice at the midpoint in Unicode scalars.

The retained count plus the dropped count equals the length of the
candidate prefix within the item cap. The Mid block uses the retained count
and appears when that count is positive. Two Mid candidates can yield one
item when the first consumes the entire JSON budget. Counting the input
would yield two. Semantic deduplication still uses the original Mid contents.
The Lean model does not cover string equality or byte slicing.
[Mid count and deduplication](../../services/agent-service/src/domain/services/memory_manager.rs#L488).
[Byte, count, and deduplication checks](../../services/agent-service/src/domain/services/memory_manager.rs#L1421).

The retained origin layers form a prefix of the ordered, already filtered
candidate layers. Halving changes the content length and preserves its origin
layer. Counting Long in the prefix of the retained length is therefore exact.
An unescaped 3,996-scalar Permanent value encodes to 4,000 scalars. Adding one
Long value with one scalar would cost 4,004, so the final Long count is zero.
An additional witness checks escaped quote, backslash, and newline costs.
[Semantic count and output](../../services/agent-service/src/domain/services/memory_manager.rs#L560).
[JSON bound](../../services/agent-service/src/domain/services/memory_manager.rs#L1499).
[Retained Long count and the 4,000 and 4,004 witnesses](../../services/agent-service/src/domain/services/memory_manager.rs#L1929).

### Semantic first occurrences

For #1113, `scan_projected_eq_take_distinct` proves that stopping after any
number of distinct projected contents returns the same ordered entries as
scanning the full list and taking that prefix. An earlier entry keeps its
layer even when a later match comes from another layer. The five-entry
selection uses the originally retrieved raw direct contents as exclusions,
including values dropped from either direct JSON block. Distinct direct
Permanent IDs set the Permanent overfetch allowance and exclude matching
semantic IDs before projection.

The model takes the repository order and projected values as input. The
caller handles provenance, reader identity, ID exclusion, and fact
authentication before the comparable content key reaches the scan. The
witnesses show how raw keys can leave a canonical duplicate and how taking
the prefix before exclusions can lose an eligible entry.
`selected_projected_long_exact` connects the scan to `selected_long_exact`
for the separate JSON scalar budget. Allocation movement is checked in Rust.
[Original projection and selection](https://github.com/Wisdoverse/novelworld/blob/81adc919b871369827f93ac7c2dd5c8f4b43887b/services/agent-service/src/domain/services/memory_manager.rs#L511-L569).
[Current `semantic_memory_content`, `build_context_with_semantic`, and tests](../../services/agent-service/src/domain/services/memory_manager.rs).

```bash
cargo test --locked -p agent-service --lib semantic_prompt_keeps_first_eligible_projected_content_across_layers
cargo test --locked -p agent-service --lib semantic_projection_moves_ordinary_content
```

## Summary window input

`MemorySummary.lean` checks the copied and borrowed input over arbitrary
chronological chat lines. Each scalar supplies its UTF-8 bytes. Taking a
prefix of scalars and encoding it agrees with slicing the original bytes at
the full byte length minus the remaining bytes. The cut advances when another
scalar has positive byte width. The same scalar quota reaches both forms.

The selector spends the formatted role header and one separator only when
another line is present. If that charge reaches the remaining budget, it stops
before the line, even when the content is empty. A line with empty content is
retained when its header fits strictly. Reversing the selected newest-first
prefix emits the corresponding chronological suffix. Encoding the joined retained scalars yields the final bytes. Those
scalars fit the budget and count each inserted separator once. The proof assumes valid UTF-8 and representable counts. It leaves string
decoding, Rust's iterator implementation, and source-window validity to the
production code.
[Borrowed input and source validation](../../services/agent-service/src/domain/services/memory_manager.rs#L398).
[Unicode and boundary oracle](../../services/agent-service/src/domain/services/memory_manager.rs#L1298).

The positive cases include a four-byte scalar with quota one and an empty
retained line. Counting consumed scalars as bytes cuts the wrong endpoint.
Allowing exact overhead admits an older header with no remaining content
quota. Omitting the separator can make the final joined representation too
long.

## Persona provenance

`MemoryProvenance.lean` states the shared requirement for chat and derived
memory. The stored chapter and source high-water must both be present.
The order is `1 ≤ source ≤ chapter ≤ current`. Derived memory also requires
the Mid or Long layer. A rewind cannot admit a row that was denied at the
later chapter. A row can become denied when its stored chapter is beyond
the rewind even if the source marker still fits.

The caller supplies current progress, reader identity, repository scope, and
whether unscoped memory is allowed. Permanent memory and committed world facts
have separate gates. The proof checks the local filter and assumes its
markers describe the supplied row. It does not prove that the repository,
cache, or authorization path supplies correct data.
[Shared conditions](../../services/agent-service/src/domain/services/memory_manager.rs#L32).
[Mid and semantic callers](../../services/agent-service/src/domain/services/memory_manager.rs#L488).
[Recent chat caller](../../services/agent-service/src/domain/services/memory_manager.rs#L603).
[Unmarked and out-of-scope regression](../../services/agent-service/src/domain/services/memory_manager.rs#L2372).

## Semantic retrieval limit

Checked against `f63cd0b8bc253e820b0d767becd24e9c9c8892aa` for
`PgMemoryRepository::search_similar` and the repository contract selector
`postgres_chat_and_memory_provenance_is_noninterfering`.

`eligiblePrefix_eq_take_filter` shows that, for any ordered list and Boolean
eligibility predicate, scanning until the requested number of eligible rows
has the same result as filtering before taking the prefix. At limit one, a
closer Mid row followed by a Long row gives a counterexample to taking the
prefix first. The model assumes the input order and supplied eligibility.
It does not prove SQL execution, vector distances, or the other visibility
clauses.

The [repository query](../../services/agent-service/src/infrastructure/persistence/pg_memory_repo.rs#L291)
ranks only eligible Long and Permanent rows. The PostgreSQL selector
uses distinct distances and verifies exact typed results from limit zero
through the full eligible set. A source-backed Mid row remains available
through its direct layer read. The Permanent row is separate from the
legacy quarantine case.

## PostgreSQL vector literal

[VectorLiteral.lean](VectorLiteral.lean) checks that the
[direct writer](../../services/agent-service/src/infrastructure/persistence/pg_memory_repo.rs#L11)
preserves brackets, commas, and the coordinate order of the joined form.
For nonempty Display text per coordinate, the UTF-8 output takes at least
`max(2, 2n + 1)` bytes for `n` coordinates. The model assumes one byte per
ASCII punctuation mark and identical Display text in both forms. The
[Rust oracle](../../services/agent-service/src/infrastructure/persistence/pg_memory_repo.rs#L346)
checks actual Display bytes for both signs and all exponents. The
[local measurement #1120](https://github.com/Wisdoverse/novelworld/issues/1120)
records allocation and CPU observations for conversion alone.

## Existing executable checks

Run the corresponding Agent tests when changing the Rust implementation.

```bash
cargo test --locked -p agent-service --lib memory_json_
cargo test --locked -p agent-service --lib selected_mid_count
cargo test --locked -p agent-service --lib selected_long_count
cargo test --locked -p agent-service --lib summary_input_preserves_exact_unicode_budget
cargo test --locked -p agent-service --lib prompt_rechecks_derived_memory_provenance_after_the_adapter
```
