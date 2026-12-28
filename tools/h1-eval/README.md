# Horizon 1 extraction-quality measurement

`tools/h1-eval` implements the `extraction-quality-v4` policy
([policy](../../docs/EXTRACTION_QUALITY_V4.md)) over the checked-in
`h1-synthetic-v6` corpus (`corpus/v6.json`). It is Structural, measurement-only
evidence, not formal Qualification or a provider-quality claim. Historical
policy files, the v1 corpus, frozen H4 cohort guard, and failed reports remain
immutable and are not rescored or compared.

Active identities: policy `extraction-quality-v4`, corpus `h1-synthetic-v6`,
response rubric `h1-extraction-v4`, semantic judge `h1-semantic-judge-v10`,
public report schema `4` for recorded and V3–V5 runs (`5` for prospective V6),
and private HTTP response envelope `2`.

Public reports explicitly carry these identities and distinguish gold alignment
from source-support measurements. `quality_status` is always
`measurement_only`; exit status 0 means `measurement_completed`, not that a
quality threshold passed.

Recorded mode is deterministic and required in CI:

```bash
cargo run -p h1-eval -- --recorded --git-sha "$(git rev-parse HEAD)"
```

Recorded mode proves structural extraction/splitter/canon validation, corpus and
rubric integrity, calibration self-consistency, and adversarial controls. It
does not produce source-support measurements or claim a provider meets semantic
thresholds.

Live mode reuses the production domain prompts, JSON request builder, chunk
scan/merge, first-appearance proof, canon reference canonicalization,
assembly, event-selection validation, and existing transport retry contract.
It intentionally does not reproduce application fresh-response schema-repair
loops: a schema-invalid character or canon response fails the case. Existing
event mapping, chronology, provenance, anti-vacuity, and gold thresholds remain
unchanged.

The judge receives the complete fixed case source plus semantic facts and opaque
response tokens, never fixture/runtime IDs. Complete serialized system and user
messages, including JSON escaping, must remain within 128 KiB; inputs above
that bound fail before judge I/O and are never truncated. The corpus whole-file
bound remains 256 KiB. Judge output remains capped at 800 tokens and 32 KiB
response bytes. These are contract limits; this README does not claim a live
provider has been verified against the new 800-token shape.

Each semantic case reports gold alignment independently from support. Public
gold fields are `gold_precision_percent`, `unaligned_percent`, and
`alignment_passed`; there are no bare `passed`, `observed_pass`,
`precision_percent`, or `hallucination_percent` public keys. Splitter and
malformed cases omit semantic fields and report only `case_check_passed`.
Recorded adversarial cases retain their measured alignment and expected-failure
control. No aggregate semantic pass count includes the local splitter.

The `source_support` measurement has four raw category counts (characters,
relationships, events, and world rules); each retains `supported`,
`unsupported`, and `undetermined` results in its denominator. Local exact
payload repeats are reported as
`exact_payload_repeats`; they retain category payload identity including
sequence/chapter/claim/evidence and are not semantically deduplicated. Support
and gold alignment may disagree. These counts describe judge judgments, not
independently proven truth. Non-semantic, measurement-failed and recorded cases
have no source-support result; they must not be fabricated as zero or supported.
A completed live case with low alignment retains its source-support counts.

The judge contract requires complete token coverage for all four actual output
universes and rejects old/missing/extra fields and old rubric labels. A
schema-valid low alignment score, unsupported result, or undetermined result is
completed measurement and is not retried. The one identical application-level
retry remains only for malformed JSON/schema/rubric/token/explanation or other
contract violations. Transport retries remain owned by the production LLM
client. No source-quality threshold or pass is inferred from support counts.

The character verdict test covers all 600 ordered pairs of lists with zero to
three verdicts per list. For an otherwise valid response, let `D` count expected
`match` or `partial` verdicts. Let `S` count extracted `match` verdicts.
If `D ≤ S`, use the following assignment for lists of any length. For each
`k` from 1 through `D`, assign the kth expected `match` or `partial` to the kth
extracted `match`. This exists and uses distinct matches. If `D > S`, every
assignment must reuse a match or leave an expected verdict unassigned.
Identity correspondence requires evidence that connects individual expected
and extracted characters.

The evaluator's source-support and exact-repeat logic is a measurement contract,
not semantic proof. Prompt and recorded tests prove mechanics only. The
[prospective measurement design](../../docs/H1_MEASUREMENT_DESIGN.md) supplies
the distinction between gold coverage, source support, and event completeness;
it does not authorize a paid run or formal adoption by itself.

Live mode requires fresh private evidence outputs:

```bash
H1_EVAL_PROVIDER=deepseek \
LLM_API_URL=https://api.deepseek.com \
LLM_API_KEY=... \
LLM_MODEL=deepseek-v4-flash \
H1_EVAL_ALLOWED_RESPONSE_MODELS=deepseek-v4-flash \
cargo run -p h1-eval -- --live --git-sha "$(git rev-parse HEAD)" \
  --metrics-output /private/h1-metrics.prom \
  --private-responses-output /private/h1-responses.jsonl
```

Both paths must be absolute, fresh, outside the checkout, and inside existing
directories. Metrics retain `llm-observability-v1` attempts, retries, usage and
latency. Private response envelope schema 2 records every non-streaming HTTP
response before parsing/fallback/retry, with bounded body bytes and 0600 Unix
permissions. Raw responses and metrics can contain model output or stable
fingerprints and must never be committed; publish only a sanitized aggregate.
Missing/inconsistent usage or evidence, timeout, request/write error, or private
write failure stops further provider calls and retains the unproven reservation.

## Bounded Vision Diagnostic (opt-in)

The existing default path requires `--live --bounded-diagnostic`, both private
output paths, and a separately registered immutable input/model/budget. It uses
the fixed `vision-diagnostic-budget-v3` profile:

```bash
H1_EVAL_PROVIDER=deepseek \
LLM_API_URL=https://api.deepseek.com \
LLM_API_KEY=... \
LLM_MODEL=deepseek-v4-flash \
H1_EVAL_ALLOWED_RESPONSE_MODELS=deepseek-v4-flash \
cargo run -p h1-eval -- --live --bounded-diagnostic \
  --git-sha "$(git rev-parse HEAD)" \
  --metrics-output /private/vision-diagnostic-metrics.prom \
  --private-responses-output /private/vision-diagnostic-responses.jsonl
```

This is non-qualifying evidence only. It cannot rerun or repair the frozen
formal cohort, lower thresholds, authorize a production model switch, or unlock
H4/formal Qualification. Profile ceilings and accounting remain enforced; they
are not account-wide or provider-enforced caps.

The fixed per-invocation profile permits at most 40 logical calls, 200 HTTP
attempts, 20,000,000 cumulative reserved/settled tokens and 35,000,000 micro-CNY
(CNY 35). Each logical call reserves five attempts at worst-case `2^20` input
tokens plus the request output cap, using four input and twelve output
micro-CNY per token. These coefficients conservatively cover the selected
DeepSeek V4.1 Flash peak prices under the policy's hard 10 CNY/USD bound.
Only complete metrics/private usage reconciliation releases unused reservation.
Uncertain accounting stops dispatch; restarting does not authorize another run.
The profile's 8192-token maximum for other operations does not raise the judge's
800-token cap. Revalidate provider context, output and prices at registration;
these frozen accounting assumptions are not a statement of current prices.
See [Qualification policy](../../docs/QUALIFICATION_POLICY.md) and
[`budget.rs`](src/budget.rs) for the registration and enforcement contract.

### Prospective CNY 10 profiles

The opt-in `vision-diagnostic-budget-v4` profile uses the same model, request
limits, token limit, call limit, and attempt limit as v3. Select it explicitly
with `--diagnostic-budget-profile vision-diagnostic-budget-v4` together with
`--live --bounded-diagnostic`. The v3 default and its CNY 35 limit remain
unchanged. V4 limits one process invocation to 10,000,000 micro-CNY (CNY 10).

The separate opt-in `vision-diagnostic-budget-v5` profile requires exactly
`deepseek-flash` for both `LLM_MODEL` and `H1_EVAL_ALLOWED_RESPONSE_MODELS`.
Select it with `--diagnostic-budget-profile vision-diagnostic-budget-v5`
together with `--live --bounded-diagnostic`. It keeps v4's CNY 10 limit,
reservation rules, and conservative rates of 4 input and 12 output micro-CNY
per token. V3 and v4 retain their exact `deepseek-v4-flash` identity. The runner
rejects mismatched model/profile settings before reading the credential, and
an unregistered response model stops the run without releasing its reservation.

The prospective opt-in `vision-diagnostic-budget-v6` profile keeps V5's exact
`deepseek-flash` model, reservation rules, 4/12 micro-CNY rates, CNY 10
invocation ceiling, and limits of 40 logical calls, 200 HTTP attempts, and
20,000,000 tokens. It uses
`strict-json-v1` only for character summary and chunk requests to DeepSeek's
official `/beta/chat/completions` endpoint; Canon and judge requests keep the
legacy endpoint. Reports add the output mode, summary/chunk schema versions and
hashes, and effective endpoint. V3-V5 remain unchanged and use legacy JSON.
Offline checks establish request mechanics only. DeepSeek Beta compatibility
and semantic extraction quality remain unverified. V6 does not authorize a paid
run; a future run needs a separate reviewed registration and exact authorization.

Before each logical call, v4, v5, and v6 reserve the largest affordable count
of physical attempts from five down to one. All three profiles check the
logical-call, physical-attempt, token, and cost limits before dispatch. Retries
and JSON fallback use the same reserved attempt count. None increases the
existing retry rules. Streaming requests fail before provider I/O.

At the 800-token output limit, two worst-case attempts reserve 8,407,808
micro-CNY. Three attempts would reserve 12,611,712 micro-CNY, so the budget
refuses a third attempt.

Only complete usage and transport-metric reconciliation releases unused
reservation. An error, missing usage, cancellation, or unknown outcome keeps
the full reservation and stops further H1 calls.

The v4, v5, and v6 ledgers are process-local. They do not persist across a
restart or enforce an account-wide or provider-side cap. A future paid run still needs
a separately reviewed registration, a durable one-shot launcher intent, and
exact user authorization before credential use. This profile change does not
provide that launcher or authorize a paid run.

No current v4, v5, or v6 live quality result is implied here. Fresh registration,
independent review, private evidence, and prospective approval are required
before any provider call. Existing formal Qualification remains on its frozen
v1 identity and cannot silently adopt v4, v5, or v6. Frozen or consumed
registrations and their launchers remain unchanged.

[World-rule support and provenance credit](../lean/RuleCredit.md) documents
the local proof and offline regression selectors for rule evidence.

Both modes fail closed on malformed corpus data, threshold drift, missing or
duplicate tokens, unregistered response models, non-commit SHA, dirty checkout,
provider schema violations, or evidence/accounting failures. Reports contain
versions, git SHA, provider/model identity, measurement status and sanitized
aggregates only; they contain no secrets, prompts, raw responses, or user data.

[The event-credit checks](../lean/EventCredit.md) cover the offline mapping and report contract.
