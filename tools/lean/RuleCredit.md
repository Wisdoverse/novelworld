# World-rule support and provenance credit

`RuleCredit.lean` models the world-rule part of `validate_judge_verdicts`
and the Canon subtotal in `provenance_scores` at
`30ee41d120b8f935d560b2c01e47ad21c703bcc8`. The two predicates mean that a
token has an extracted owner marked match and that the supplied nonblank
excerpt occurs verbatim in that owner's description. The model assumes
the schema and token roster checks already passed.
[Judge parser and validator](https://github.com/Wisdoverse/novelworld/blob/30ee41d120b8f935d560b2c01e47ad21c703bcc8/tools/h1-eval/src/main.rs#L2897-L3085).

For any list of support pairs, changes in alignment outside the cited
owners preserve acceptance. Distinct excerpts may share an owner. The
irrelevant-quote example binds a literal while the relevance relation is
false. Source support is an independent judge observation. The proof
leaves JSON validation, error precedence, literal search, and semantic
entailment to their respective checks.

An invalid Canon contributes zero to the provenance numerator. Extraction
characters and relationships can still earn credit through their own
chapter checks, which the model treats as an input count.
[Recorded provenance scoring](https://github.com/Wisdoverse/novelworld/blob/30ee41d120b8f935d560b2c01e47ad21c703bcc8/tools/h1-eval/src/main.rs#L1796-L1841).

Run `lean -j1 -DwarningAsError=true tools/lean/RuleCredit.lean`.
The H1 evaluator tests `rule_supports_bind_to_extracted_descriptions_without_repair`,
`rule_supports_allow_compounds_but_do_not_prove_semantic_entailment`,
`corpus_policy_identity_fails_closed`, and
`invalid_canon_cannot_earn_its_own_provenance_credit` exercise the executable
contract. Issue #962 records this offline coverage.
