# Private-preview-v1 Qualification Policy

Version: **`private-preview-qualification-v1`**. This reviewed change approves
the policy; the baselines, thresholds, live runs, and H1–H5 gates it defines
remain open. It does not claim that any live product slice is
release-qualified.

## Rapid-iteration acceptance

Operator decision, **2026-09-06**: the current private rapid-iteration phase
does **not require human acceptance**. Development, merge, and private
iteration delivery do not wait for manual keyboard/screen-reader/mobile,
non-author human journey completion, or human voice/content-quality approval.
This applies throughout the active roadmap goal. Agents adjudicate engineering
tradeoffs from first principles and executable evidence for correctness,
security, reliability and operability; no additional human decision or approval
is required within this private iteration scope. This is an execution-phase
decision, not a change to the frozen Qualification contract below.

Operator update, **2026-10-12**: use the [small-team review rules](../CONTRIBUTING.md#small-team-review) for private iteration.

- One non-author agent review of the final diff is sufficient for routine changes.
  Add a separate plan review for the risks listed in the small-team rules or the Diagnostic registration.
  Rapid-iteration acceptance needs no additional human sign-off.
- All affected automated tests and required CI remain blocking, including
  browser accessibility, strict FSD, backend Cloud Native/DDD/microservice
  architecture, security, privacy, data-integrity and recovery gates where
  applicable. Removing human acceptance does not remove accessibility basics.
- Record this delivery as **Landed/Structural**, not Release-qualified or
  human-approved. Missing human observations remain **unverified / NOT RUN**;
  an agent review or automated check never becomes a human result.
- Human-only issue #169 is not planned for this phase; retain its history and
  unexecuted handoff, and archive it rather than mark its checklist passed.
  Human-review gaps in #222/#230 do not block rapid iteration. Their separate
  live-model and formal-qualification gaps remain open.
- Do not change prior cohort denominators, frozen model/evaluator identities,
  quality thresholds, retry rules or failed results, including failed #236.
  New revisions and bounded Diagnostics are authorized when supported by a
  causal hypothesis and independent agent plan review. Do not repeatedly
  sample an unchanged failed revision to obtain a pass or tune historical
  cohorts after seeing their results.
- The existing default Qualification/H1 registration keeps its historical
  `deepseek-v4-flash` identity, profile, fixtures, and evidence; it is frozen
  and is never automatically migrated. A new current-Flash four-layer
  Diagnostic uses `deepseek-flash` only through prospective registration v6
  tracked by [#428](https://github.com/Wisdoverse/novelworld/issues/428). As
  checked on 2026-09-26, DeepSeek's [Models & Pricing
  documentation](https://api-docs.deepseek.com/quick_start/pricing/) identifies
  that API alias as V4.1-Flash and says the retired alias is routed there; this
  is not an immutable backend-weight attestation.
- The prospective Diagnostic is a separate structural path: it does not
  revise H1 or turn a Diagnostic into quality evidence.
- Before any paid Diagnostic, register the hypothesis, immutable commit,
  corpus/policy/prompt identities, configured and allowed response models,
  and enforceable request/token/spend ceilings. Reserve a conservative
  worst-case allowance before each request, including bounded retries, and
  stop before a ceiling can be exceeded. If the runner cannot enforce these
  ceilings, add and verify that control before calling the provider; a
  post-run cost threshold is not a spend cap. Retain failures and complete
  usage evidence; keep credentials and raw responses outside Git and public
  reports. This delegation does not authorize account top-ups or public
  deployment and does not automatically unlock H4 or formal Qualification.
- The H1 evaluator keeps `vision-diagnostic-budget-v3` as its default profile
  with its existing five-attempt reservations and 35,000,000 micro-CNY limit.
  The separate `vision-diagnostic-budget-v4` option sets a 10,000,000
  micro-CNY process-invocation limit and reserves the largest affordable
  attempt count before each logical call. Its retries and JSON fallback share
  that reservation. The opt-in `vision-diagnostic-budget-v5` profile keeps
  those CNY 10 limits, reservation rules, and conservative 4/12 micro-CNY
  input/output token rates, but requires exactly `deepseek-flash` for both the
  request model and allowed response model. V3 and v4 keep their exact
  `deepseek-v4-flash` identity. Model/profile mismatches fail before credential
  access; an unregistered response model stops the run and keeps its reservation.
  The prospective opt-in `vision-diagnostic-budget-v6` profile retains V5's
  model, reservation rules, rates, CNY 10 ceiling, 40 logical-call, 200
  HTTP-attempt, and 20,000,000 token limits. It enables `strict-json-v1` only
  for character summary/chunk requests to the official DeepSeek
  `/beta/chat/completions` endpoint; Canon and judge traffic remains legacy.
  Reports record the mode, schema versions and hashes, and effective endpoint.
  V3-V5 remain unchanged. Offline checks do not
  prove Beta compatibility or semantic quality, and V6 does not authorize paid
  execution; a new reviewed registration and exact user authorization remain
  required.
  The ledger is process-local, not durable across restart or enforced by the
  provider. V4, v5, and v6 do not change frozen results, registrations, launchers,
  or formal H1 adoption. Paid use still requires a new reviewed registration, durable
  one-shot intent, and exact user authorization before credential use.
- Formal Qualification/Observation and broader release/support claims still
  use their versioned evidence contracts. Before leaving this rapid-iteration
  phase, explicitly review the next acceptance policy and any deferred human
  evidence; do not silently promote a rapid-iteration result.

The operator accepts the temporary lack of direct human usability and quality
evidence for private iteration. Reversing this decision restores the deferred
human-review work without rewriting historical results or production data.

## Decision contract

NovelWorld qualifies a user outcome, not a component or endpoint. A journey
starts after an operator completes first-admin and model setup, and is eligible
only when its source, deployment, platform, language, and provider configuration
are inside the declared [`PRODUCT_CONTRACT.md`](./PRODUCT_CONTRACT.md) envelope.
Success requires one authenticated reader to:

1. import a source and receive a non-empty, source-proven world;
2. read to an unlocked checkpoint;
3. commit and replay a character conversation;
4. enter as an original player and commit a branch or open-world action;
5. recover the same committed state after disconnect and service restart; and
6. export the owned state and complete account or novel deletion inside the
   documented boundary.

An in-envelope import that ends in an actionable, bounded failure is measured
as recoverability, not journey completion. A rejected unsupported or malformed
source is successful negative handling only when the declared error, cleanup,
and provider-call bounds hold.

## Evidence classes

| Class | Required identity | Permitted claim |
|---|---|---|
| Structural | Commit, fixture/policy version, deterministic report where applicable, and required CI | The checked implementation enforces the exercised contract |
| Baseline | Structural identity plus target environment, configured provider/model, returned model identifiers, corpus/version hashes, raw observations and aggregates, and reviewer | Observed values only; no pass threshold or support claim |
| Qualification | Pre-approved threshold policy plus a matching final-commit baseline/report and required reviews | Only the exact tested slice is release-qualified |
| Observation | Immutable deployed artifact/configuration plus the approved observation window | The deployed slice met its SLO/quality/cost policy for that window |

Branch output, a synthetic fixture, a provider connection test, or a green
capacity run cannot substitute for a live qualification report. The
deterministic test provider and recorded fixtures never satisfy the
`configured provider/model` identity that Baseline and Qualification evidence
require.

### DeepSeek v4 Flash journey entrypoint

The journey runner requires a clean commit, digest-pinned base and candidate
release manifests, and an operator-owned JSON file
outside the checkout with exactly `provider`, `api_url`, `model`,
`thinking_enabled`, and `api_key`. The accepted slice is `deepseek`,
`https://api.deepseek.com`, `deepseek-v4-flash`, with product thinking enabled.
The base must contain response-model telemetry, be a strict Git ancestor of the
candidate, and differ in at least one application image digest. Keep every
private input readable only by the operator. A non-qualifying Diagnostic run is:

```bash
tests/e2e/live_deepseek_journey.sh \
  --evidence-class Diagnostic \
  --slice core \
  --config /private/path/deepseek.json \
  --output-dir /private/path/novelworld-diagnostic \
  --git-sha "$(git rev-parse HEAD)" \
  --base-manifest /private/path/base.env \
  --candidate-manifest /private/path/candidate.env
```

Qualification additionally requires a pre-registered cohort and its immutable
ledger, both outside the checkout. Run exactly three core attempts, each with a
new pre-created empty output directory:

```bash
for attempt in 1 2 3; do
  output="/private/path/novelworld-core-${attempt}"
  install -d -m 700 "$output"
  tests/e2e/live_deepseek_journey.sh \
    --evidence-class Qualification \
    --slice core \
    --config /private/path/deepseek.json \
    --output-dir "$output" \
    --git-sha "$(git rev-parse HEAD)" \
    --base-manifest /private/path/base.env \
    --candidate-manifest /private/path/candidate.env \
    --cohort-manifest /private/path/cohort.json \
    --ledger /private/path/cohort-ledger.jsonl
done
```

The opt-in `h4-cohort-v2` manifest binds both releases' prompt versions and
domain/schema Git trees from their committed source. Its canonical identity
contains the v2 marker and the complete source pair. Preflight re-derives the
identity and requires exact equality before any ledger `Started` record.
Core checks the baseline Canon and branch facts retained through upgrade;
the legacy-character slice checks fresh candidate facts, including the branch
response and persisted transition. Core world turns 1–6 require the baseline
prompt and turns 7–12 require the candidate prompt. Missing, mixed, or
unexpected versions fail. Both slices share one cohort identity and ledger.
The v1 manifest, defaults, historical cohorts, and core-only registered
Diagnostics keep their existing behavior. V2 changes no threshold, slice,
denominator, corpus-adoption requirement, or terminal-cohort rule. In
particular, the current unadopted H1 corpus still blocks Qualification.
Tooling support grants no provider execution or Qualification readiness.

Only after that ledger contains three matching core `Started`/`Passed` pairs,
run the one bounded legacy-character smoke with the same cohort, ledger,
candidate, provider, and registered input. It uses a fourth empty output
directory and does not enter the core 3/3 denominator:

```bash
output=/private/path/novelworld-legacy-character
install -d -m 700 "$output"
tests/e2e/live_deepseek_journey.sh \
  --evidence-class Qualification \
  --slice legacy-character \
  --config /private/path/deepseek.json \
  --output-dir "$output" \
  --git-sha "$(git rev-parse HEAD)" \
  --base-manifest /private/path/base.env \
  --candidate-manifest /private/path/candidate.env \
  --cohort-manifest /private/path/cohort.json \
  --ledger /private/path/cohort-ledger.jsonl
```

Every ledger-v1 record includes `journey_slice` (`core` when absent in an older
record) and reuses the standard `Started`/`Passed`/`Failed` states. A failed or
abandoned compatibility attempt makes the cohort terminal. The runner creates
a unique Compose project, prefix, volumes, and loopback port. Core adopts the
registered base and upgrades the same volumes to the candidate; the separate
legacy smoke cold-adopts the already-qualified candidate on fresh volumes. It
never joins or restarts the default `novel-*` deployment and verifies that the
pre-existing Docker inventory is unchanged. It uses PostgreSQL authority
without Redis or S3 and removes only its isolated resources. Raw metrics,
release logs, private reports, and account exports remain private; only the
sanitized aggregate report is eligible for review or commit.

Run H1 and H3 live evaluation separately at the same clean commit with their
documented `--metrics-output` option. The resulting reports identify returned
models and force `thinking_enabled: false` for schema-bound JSON calls. A later
evidence commit records the immutable reports, so `evaluated_git_sha` identifies
the code that ran while `evidence_commit` identifies the commit that packages
that evidence; they cannot be the same self-referential value. A Diagnostic run
cannot repair a failed cohort or substitute for Qualification and human review.

### Vision journey Diagnostic — separate single-start registration

The selected rapid-iteration model uses an explicit, separate path in the same
runner. It does not change the Flash entrypoint or frozen Qualification cohort.
Tooling work [#322](https://github.com/Wisdoverse/novelworld/issues/322) is not a
live execution approval or evidence that H3/H4 passed. The bounded four-layer
memory and release-upgrade result is owned by
[#378](https://github.com/Wisdoverse/novelworld/issues/378); the broader H4
release-upgrade and pending-projection result remains
[#230](https://github.com/Wisdoverse/novelworld/issues/230).

Before execution, independently review one private, secret-free registration
with schema `vision-journey-registration-v1` or the separate prospective-summary
Diagnostic schemas `vision-journey-registration-v2` and
`vision-journey-registration-v3`, or the four-layer lifecycle schema
`vision-journey-registration-v4` or keyless local-embedding schema
`vision-journey-registration-v5`, or the prospective current-Flash four-layer
schema `vision-journey-registration-v6`. V1 has exactly these
fields: `schema`,
`budget_id`, `hypothesis`, `candidate_git_sha`, `base_manifest_sha256`,
`candidate_manifest_sha256`, `base_application_image_ids`,
`candidate_application_image_ids`, `profile_sha256`, `product_fixture_sha256`,
`prompt_schema_identities`, `limits`, `output_dir`, and `ledger_path`.
V2 through V6 additionally require `network_subnet`: JSON null retains automatic
Docker allocation; a string must be one canonical strict IPv4 RFC1918 /28. V1
rejects this extra field. The canonical registration hash binds this selection;
it does not alter prompt/source identities or the fixed budget/product fixture.

For explicit selection, the supported qualification adapter derives
`RELEASE_QUALIFICATION_SUBNET` only from the registration, clearing inherited
values. Before protected configuration and Started, it checks the default local
Unix Docker endpoint, matching Linux host/kernel metadata, absence of Desktop
and rootless modes, and the daemon default bridge's exact subnet/gateway/device
in host IPv4 routes across all tables. Missing or ambiguous evidence fails
closed. This is a bounded operator environment check, not attestation against
malicious local root. Every other Docker allocation and non-default route is
checked for overlap; no daemon, route or existing resource is modified.

The adapter generates only `novel-net.ipam.config[0].subnet` in a fixed 0600
Compose overlay under the owned external release-state directory. Exact bytes
are checked on reuse; arbitrary paths/content and symlinks are refused. The
original versioned Compose file and this same second `-f` serve cold adoption,
upgrade and runner restart. Null/v1 retains the original one-file argv. The
cold empty-project and clean-checkout gates remain mandatory. Creation rechecks
topology, durably records an attempt, then binds the created Compose network's
name, labels, subnet and immutable ID. Upgrade/restart must retain that identity;
disappearance, drift or ambiguous creation stops without fallback allocation.
Topology/overlay/attempt/observed identities stay in private evidence. Cleanup
removes only proven owned resources; an unproven network identity is preserved.

`prompt_schema_identities` must equal the source-derived result of
`diagnostic_journey.source_identities(root, base_sha, candidate_sha)`; it binds
the actual base/candidate prompt constants and domain/schema Git trees.
The review freezes the SHA256 of the registration's UTF-8 canonical JSON
(`ensure_ascii=False`, sorted keys, compact separators, no trailing newline).

Registration v1 retains `h4-product-input-v1` and its original schedule. V2
selects only `tests/e2e/fixtures/h4-journey-v2.json` (`h4-product-input-v2`): seven
base chats stay unenrolled across the real upgrade, then ten newly committed
self chats form one prospective summary window. Five fixed extra chats after
world action 11 complete that window; one resumed chat gives eighteen chats,
thirty-six messages and the same twelve world actions. V2 verifies exact source
turns/message pairs, the sole fenced Mid result and its provenance before and
after restart, and one logical summary across process generations (bounded
transport retries remain allowed). Cross-version authority comparison removes
only the seven new summary fields and separately proves every legacy default;
ordinary same-schema replay/negative comparisons retain those fields. Failed or
unknown windows stop the Diagnostic without reset or make-up calls. Mid selection
is evidence of retrieval, not semantic quality or recovery of an interrupted
summary call. V2 cannot be used for Flash, a Qualification cohort or the legacy
character slice. Existing fixture bytes, failed ledgers and formal policies are
unchanged; each Diagnostic still needs a new prospective approval and actual
useful runtime artifact pair. Fixture validation precedes protected configuration.

V3 reuses the exact V2 fixture and schedule for an upgrade where summary
enrollment is already active on both releases. The seven base chats must retain
sequences 1 through 7 across the upgrade, and candidate chats continue at 8
through 18. Overall sequence 10, the third candidate chat, is the sole anchor;
its source is exactly the seven base and first three candidate turns and their
twenty messages. The runner binds the anchor and memory identity immediately,
accepts only the existing fenced pending-to-saved states, requires exactly one
logical summary call, and proves the same Mid result and provenance after
restart. Full authority bytes must remain equal across this same-schema upgrade.
Terminal or unknown state, identity/fence drift, a second dispatch, or any other
Mid result fails closed. This is durability and retrieval evidence; it does not
prove semantic quality or interrupted-provider-call recovery. V3 does not
authorize registration, spending, or use of an unapproved runtime artifact pair.

V4 reuses the V2 product fixture and selects the checked-in
`four-layer-journey-diagnostic-v2` budget profile. A separate protected OpenAI
configuration must name the exact `https://api.openai.com` origin and
`text-embedding-3-small` model; it is accepted only with V4 and is never copied
into registration or public evidence. Its DeepSeek side uses the current
`deepseek-v4-flash`; the frozen v1 profile retains its historical
`deepseek-flash` identity. The base release completes 30 self-chat
turns and exactly three fenced Mid summaries with matching 1,536-dimension Long
rows. The same PostgreSQL volume and budget cross a strict-descendant release
upgrade, then the candidate reaches 60 turns and six Mid/Long pairs. After Agent
restart, a fresh login sends turn 61. Its trace must contain one content-free
selection marker with positive Short, Mid, Long, and Permanent counts. Six
windows make the Long selection independent of the latest-five direct Mid
bucket after content de-duplication. Exact snapshots must survive upgrade and
restart; export must contain 122 chat messages, six Mid, six Long, and the
expected Permanent facts before scoped account deletion removes them. Sealed
PostgreSQL receipts must reconcile with DeepSeek generation and OpenAI embedding
metrics. V4 is a single prospectively approved Diagnostic, not provider quality,
formal H3/H4 qualification, interrupted embedding recovery, or permission to
spend.

V5 preserves the V4 product schedule and four-layer assertions but selects the
compiled `four-layer-journey-diagnostic-v3` profile. Generation is still the
exact DeepSeek model. Embeddings use the opt-in, digest-pinned CPU TEI service,
the immutable `Qwen/Qwen3-Embedding-0.6B` Hub revision, the internal
`http://embedding:80` origin, no API key, and no host port. Both manifests must
pin the same Nginx probe image. Before the exclusive Started append, the runner
proves an empty registration-bound project, cold-adopts the base without provider settings, verifies
the TEI container/cache ownership and command, then checks health, model identity,
usage, and exactly 1,024 finite provider values through that Nginx container;
Agent zero-pads this exact model's vectors to the 1,536-dimension store. Failure in
this phase writes no report. Cleanup removes only labelled resources after the
Docker operations have completed and three inventory reads remain stable. An
interrupted or otherwise unknown Docker outcome preserves resources and writes a
registration-bound `Frozen` control record without claiming `Started`;
after Started, ordinary evidence-gated cleanup applies. A V5 registration still
requires a reviewed strict-descendant application artifact pair and explicit
authorization; checked-in support is not live lifecycle evidence.

V6 uses `vision-journey-registration-v6`, report kind
`h3-h4-four-layer-diagnostic-v6`, and only the compiled
`four-layer-journey-diagnostic-v4` profile in
`tools/llm-budget/diagnostic-v4.json`. It selects `deepseek-flash`; V1–V5 keep
their existing identities and cannot select this profile. V6 reuses V5's
four-layer schedule, V2 product fixture, local TEI model/revision and probe,
`llm-diagnostic-budget-v2` wire contract, and existing limits (2,000 attempts,
20 million tokens, 35 CNY, and at most 14,400 seconds). The new profile changes
only the profile name and model from the V3 local-embedding profile; prior
profile and fixture bytes remain unchanged.

V7 adds `vision-journey-registration-v7` and report kind
`h3-h4-four-layer-diagnostic-v7`. It keeps the exact V4 compiled profile,
DeepSeek model, payer wire, model revision, dimensions, V2 fixture, four-layer
schedule, deadlines, and terminal rules. The entire invocation must register
`max_cost_micro_cny` at or below `10000000`, including retries and uncertain
outcomes. The compiled historical profile maximum remains unchanged.

Only V7 has an `infrastructure` field. It contains exactly `images`,
`evidence_sha256`, and `risk_review_sha256`. Each role map contains exactly
`POSTGRES_IMAGE`, `NGINX_IMAGE`, and `EMBEDDING_IMAGE`. Image references must
have immutable repository digests and fit within 512 characters. Each evidence
value is the lowercase SHA-256 of that role's independently reviewed artifact
audit; `risk_review_sha256` binds the independent risk disposition. The
canonical registration SHA authenticates all these values. Both manifests
must match the registered PostgreSQL and Nginx images and keep identical Redis
images. Both Compose callers and prestart resolve TEI and Nginx from this
binding. The original profile image fields and bytes remain frozen; V1–V6
cannot add this field or replace their image identities.

The V7 embedding overlay sets both `RAYON_NUM_THREADS` and `MKL_NUM_THREADS`
to `4`, matching the local service's four-CPU quota. The captured helper applies
these limits to the baseline and candidate. Prestart rejects missing, duplicate,
or changed thread settings before the probe. Older profile-only overlays keep
their existing bytes. Changed source and configuration need fresh evidence;
this setting does not qualify an earlier registration or extend its deadlines.

The runner copies the canonical V7 registration to a private file beside its
captured release adapter, outside the changing checkout. It supplies the
already-approved `RELEASE_DIAGNOSTIC_REGISTRATION_SHA256` and removes any
inherited value. Release requires the file and expected SHA together, verifies
private ownership and permissions, captures the bytes before checkout, and
checks the actual budget UUID, profile digest, and limits. The existing
provisioning marker also binds this registration SHA. Missing or replaced
bindings block admission, restart, upgrade, and rollback. Stop and cleanup
remain available.

Evidence digests bind reviewed documents. They do not establish fresh scans,
package compatibility, recovery, or model readiness. Fresh provenance, scans,
SBOMs, independent risk review, all eight real payer probes, and registered
prestart remain required. V7 support alone admits no source pair. Before an
artifact plan, the #378 execution record must name the full baseline B and
candidate C SHAs and record a non-author source review. B must be a strict
ancestor of C. Both must contain the Diagnostic admission fix from [PR
#554](https://github.com/Wisdoverse/novelworld/pull/554). The review must verify
the exact source delta, frozen-input hashes, change scope, and build-input
preflight with its limits. An immutable review receipt must bind the pair and
reviewed inputs. Record its SHA-256 in the issue. Capture the exact record and
receipt in the artifact plan, and bind later artifacts and registration to the
same B/C pair. A source or input change requires a new review. Issue edits,
descendants, and old approvals transfer no eligibility. This policy approves no
pair. All failed, Frozen, consumed, and expired packets remain terminal. Exact
registration review and explicit authorization remain required before paid
execution. Parent #378 stays open.

The V4 profile reserves local embedding at zero micro-CNY. Before #706,
PostgreSQL rejected that reservation, so every embedding dispatch was denied.
Both B and C must contain migration 0037 and the edited 0028 from #706. The
source review must verify these exact migration bytes. A prestart database must
replay that full chain. After a zero-cost receipt exists, an older migration
bundle cannot replay. Recovery is forward only; see
[DEPLOY](../DEPLOY.md#zero-cost-diagnostic-reservation-migration-0037). This
fix changes no profile, registration, budget, or consumed record. It authorizes
no rerun and no paid execution.

As checked on 2026-09-26, DeepSeek's [Models & Pricing
documentation](https://api-docs.deepseek.com/quick_start/pricing/) lists
`deepseek-flash` as DeepSeek-V4.1-Flash and says the retired
`deepseek-v4-flash` name is routed to that model. This dated API description is
not an immutable backend-weight attestation. Structural support in #428 is not
paid-run authorization or live evidence. A new paid attempt requires
[#428](https://github.com/Wisdoverse/novelworld/issues/428) to merge first,
followed by the mandatory remote-profile validation fix
[#429](https://github.com/Wisdoverse/novelworld/issues/429), plus a fresh
exact registration and artifact pair independently reviewed, and explicit
authorization for that registration. Frozen or consumed registrations remain
terminal and cannot be renewed or rerun. Issue bodies and Project 4 own current
execution and live-evidence status.

The pair recorded in child [#601](https://github.com/Wisdoverse/novelworld/issues/601)
is historical source-only eligibility:

- Baseline B: `0019710655cf12ebf71bd54801783f2f4f2859c5`.
- Merged candidate C: `3eaecd8beae73817d262e4c249d8e3d0996fa986`.

That review applied only to those exact revisions and inputs. Preserve its
source-only conclusion and the #555, #544, and #536 history. It approves no
replacement pair, descendant, artifact, registration, or execution.

The previous pair tracked by [#555](https://github.com/Wisdoverse/novelworld/issues/555)
remains historical: `a501af77c58b8973cf341fb22d9c924d85b06afb` →
`0019710655cf12ebf71bd54801783f2f4f2859c5`. Its registration expired unused.
Its reviews, scans, artifacts, waivers and authority do not validate or transfer
to a new pair. Preserve that history and the existing #544 and #536 records.

The clean runner checkout, candidate manifest, and new registration must bind
the full C SHA in the independently reviewed execution record.

The pair tracked by [#544](https://github.com/Wisdoverse/novelworld/issues/544)
remains historical: `ac04165dd13b210876dcb4d1a736b1c99f128f39` →
`08af672235254885c5832354c5e8acb3daae25ef`. It includes the runtime package
change from [PR #539](https://github.com/Wisdoverse/novelworld/pull/539) and the
reader from [PR #543](https://github.com/Wisdoverse/novelworld/pull/543). The
rejected pair tracked by
[#536](https://github.com/Wisdoverse/novelworld/issues/536) also remains
historical: `25e815e49d5d8f5ea594789acd03c76b835de990` →
`a7c8c688e1633d3127d67561267722f9127a5cb1`. Its artifacts failed the configured
scan gate. Keep all earlier audit links, artifact bindings, registrations, and
terminal records unchanged. Do not rebuild, rescore, rerun, or refill historical
runs. No old artifact, finding disposition, or authorization transfers. Keep
expired scan evidence and prior waivers historical. Do not reuse them as fresh
evidence.

V7 uses the authenticated canonical PostgreSQL, Nginx, and TEI binding from [PR
#552](https://github.com/Wisdoverse/novelworld/pull/552) and [ADR
0004](./adr/0004-durable-diagnostic-budget.md). Both release manifests must use
pair-identical infrastructure references. Bind their PostgreSQL and Nginx
references to the authenticated V7 registration. Bind TEI and the Nginx prestart
probe to the same V7 registration. Keep both Compose callers on these captured
references. Require fresh role provenance and compatibility evidence. Use a
fresh scanner database. Apply the canonical HIGH/CRITICAL scan gates. Do not
change any threshold or transfer an old scanner waiver.

The frozen V6 `embedding_probe_image` override
`nginx:alpine@sha256:db35bfc6b2951e7f8a72db5db120288c127ffaeeb4a6d4b95a26fead017d5913`
is historical only. It is not fresh V7 infrastructure evidence. Source and
ordinary deployment defaults use Nginx
`nginx:alpine@sha256:060849a174666c53439dc7cecbf8f67e225c7cbfb1a44ca97915d9a172a81e6d`.
Keep ordinary local embeddings disabled by default. Preserve the supported
external embedding mode and deployment defaults.

Keep the compiled `four-layer-journey-diagnostic-v4` profile unchanged. Preserve
DeepSeek-only generation, model identity, local embedding model and revision,
vector contract, payer wire format, and quotes. Keep retries, deadlines, stop
rules, metrics, cleanup, the V2 fixture, and the four-layer schedule unchanged.
Keep the compiled profile maximum at 35 CNY. Set `max_cost_micro_cny=10000000`
in a new registration. This is a 10 CNY whole-invocation cap. It includes every
attempt, retry, and uncertain outcome. It is not a per-request allowance. Keep
the separate H1 v3 five-attempt upfront reservation unchanged. No previous
authorization transfers.

Bind all twelve application images to exact source SHAs, immutable image IDs,
repository digests, and filesystem layers. Record ELF hashes for all five Rust
services. Record complete compiled and served frontend file maps. Derive fresh
`world-turn-v4` prompt, Canon, branch, and schema bindings. Preserve the native
affected-layer predicate. At least one affected application image must change
its digest, image ID, and filesystem layers together. When web frontend build or
runtime inputs differ between B and C, require real compiled and served frontend
byte changes. Require corresponding changes to the frontend digest, image ID,
and filesystem layers. Apply the input classification below before comparing
web inputs. A pair may retain unchanged frontend bytes only when independent
review proves all active web inputs identical. A mixed Rust/frontend pair cannot
use its Rust change to bypass the byte-change requirement for active web inputs.

For a Linux/web runtime pair, record the complete copied frontend-context diff.
Include all package, manifest, and lock changes. Exclusions apply only to exact
desktop paths or exact test packages under the conditions below. Do not exclude
a directory, an entire lockfile, a build tool, or all development dependencies.

Independent review may exclude an exact desktop path only if the desktop build
alone uses it beyond the context copy. Check build scripts, plugins, pinned content
scanners, generators, dependency resolution, explicit source overrides, and
runtime copies. Directory names and unchanged imports are not proof. Keep the
required desktop CI for changed desktop inputs.

Independent review may exclude an exact changed test package and its supporting
lock entries only when all these conditions hold:

- Record each package version and every excluded lock entry.
- Prove that installation only stores and links the changed package. No install
  lifecycle script or web build step may execute its changed code.
- Prove that compilation, type resolution, scripts, generators, plugins,
  scanners, explicit source overrides, and runtime copies use no changed input.
  Include imported tests, declarations, and pinned content scanners in this
  check. Check effective compiler and command selection and dependency resolution.
- Keep the required tests and CI for the changed dependency. Keep the security
  policy, fresh scans, SBOMs, and independent risk review.

A development-dependency label or equal output alone is insufficient. All
remaining active web source, dependencies, toolchains, build arguments, image
recipes, and runtime configuration must be identical. Require complete compiled
and served maps and HTTP equality for unchanged frontend artifacts. Unknown
use, incomplete coverage, or unexplained output differences block exclusion.
Active web-input changes retain the frontend byte-change requirement.

Apply these exclusions only in fresh exact-pair source and artifact reviews
under the new merged policy revision. Historical findings, registrations, and
terminal results keep their original rules. This amendment grants no source-pair
or artifact admission. Keep the native affected-image predicate and all quality,
budget, financial, prestart, and authorization controls unchanged.

For both releases, retain fresh source-equivalence and artifact
evidence, complete compiled and served frontend maps, and HTTP coverage.
Unchanged bytes do not transfer earlier admission. Record all five Rust outputs
honestly. Shared Rust inputs may
produce unchanged Rust outputs. Revision labels alone do not prove an
application change.

Require fresh infrastructure scans and all twelve application scans. Require
complete SBOMs and an independent risk disposition. Require all eight actual
payer probes, keyless readiness checks, and financial checks. Bind a new exact
registration to C and all reviewed evidence. Require independent packet review
and explicit authorization. Run mandatory registered prestart before any paid
execution.

Only after an independent review approves the exact source record in #378 may a
separately reviewed artifact-production plan proceed. Artifact production,
registration, paid execution, and qualification each require their own
evidence. This policy defines the eligibility rules; it approves no source pair
and grants no artifact, prestart, paid-execution, or live-qualification authority. It proves no live model compatibility, H1/H3/H4
quality, formal qualification, production readiness, RTO, backend schema
upgrade, or saved-action recovery from PR #492. Parents #378, #230, and #222
remain open. Preserve every frozen, failed, consumed, and expired packet
unchanged.

CI runs the real-schema regressions against its digest-pinned disposable
`test-postgres` database. Local runs name the container with
`NW_H4_TEST_POSTGRES` and may override `NW_H4_TEST_PGUSER` /
`NW_H4_TEST_PGDATABASE`. The player-entry selector test also requires
`NW_H4_TEST_POSTGRES_DISPOSABLE=1`: it mutates public rows, removes and verifies
its exact random subject rows, and must never target a shared database. The
snapshot check uses temporary copies of real column definitions and rolls back.
Neither test starts a service or calls a provider. Message persona provenance is
projected from the matching durable turn; raw message values remain unchanged
and mismatched scope, identity or chapter fails validation.

The fixed profile is `tools/llm-budget/diagnostic-v1.json`: official DeepSeek
origin, `deepseek-flash`, thinking disabled. Its 4 input / 12 output micro-CNY
per-token reservations cover the [official 2026-09-10 peak Flash prices](https://api-docs.deepseek.com/quick_start/pricing/)
under a hard 10 CNY/USD bound. Recheck the official price and an authoritative
reference FX rate before every registration, and stop if either implied
coefficient is higher; never loosen the bound after observing a result. `limits` contains
exactly `profile`, `max_attempts`, `max_tokens`, `max_cost_micro_cny`, and an
absolute UTC `expires_at`. Zero allowance is valid; no renewal or refill is
performed. Keep registration/config files mode 0600, output and ledger parent
directories mode 0700, outside Git. Paths must be canonical absolute paths
without symlinks. Pre-create an empty output directory, but **do not create the
ledger**: its name must be `<budget_id>.jsonl` in a separate private directory.

Only after the separate prospective approval, invoke the existing entrypoint
with its normal config/output/SHA/base/candidate arguments plus:

```text
--evidence-class Diagnostic --slice core
--diagnostic-registration /private/path/vision-registration.json
--diagnostic-registration-sha256 <approved-canonical-registration-sha256>
```

Do not supply a cohort or Qualification ledger. Pre-pull the registered images
beforehand: read-only source/image checks precede reading protected model
configuration. Both versions must be strict-ancestor, genuinely different
application artifacts, with exact registered image IDs/repository digests and
different filesystem layers in an image corresponding to a changed application
build input. The runner maps known inputs from the current release Dockerfiles:
runtime source, Cargo manifests/lockfile and Rust image inputs; frontend
package/lock/workspace files, build configuration, assets and image inputs.
The compiled `tools/llm-budget/diagnostic-v1.json` is an exact four-payer input
exception, not permission to change the frozen profile or bypass registration
and capability equality. Ordinary docs/test/tool changes do not qualify.
Dependency-only changes can be candidates, but unchanged corresponding layers,
metadata-only rebuilds or a change only in an unrelated image are rejected.
This bounded mapping is not a dependency graph or proof of causality: build
inputs can include development dependencies or produce identical runtime
output. Prospective review must establish a useful change and reject fabricated
version pairs. All six image identities remain checked. All four
paying-service capability probes for both versions pass before cold adoption.

For a registered Diagnostic only, the runner may retain the already decoded and
stripped service stdout observed during response-model collection as bounded
private evidence. This is observed text for application diagnosis, not a raw
provider response or stderr capture. Exclusive 0600 writes and the existing
cleanup synchronization provide the stated persistence boundary; no independent
hard filesystem fsync deadline is claimed.

During a journey, each service's parsed response-model markers must extend
the last accepted sequence for that container ID. A changed ID starts a new
sequence. A shortened or changed prefix fails collection. This compares
parsed observations only and cannot establish what the service emitted
between captures.

Exclusive creation and file/directory fsync of `Started` precede deployment or
provider work. Any existing ledger, including an empty or truncated file,
prohibits reuse. The supported cold release provisions the single durable
budget; upgrade and restart reuse it. The runner reconciles complete PG
receipts at lifecycle boundaries rather than treating process metrics as an
authoritative balance.

Before allowing PG deletion, the sealed, fully settled terminal receipts must
also match the final selected process-generation counters by operation:
HTTP attempts, input/output/cache tokens and billable token classes. Missing
generations or mismatched counts fail closed; unknown reservations are not
invented HTTP usage. Logical usage-report counts are not receipt counts because
empty-JSON retries may add usage without another logical report. A late
settlement/metric race may conservatively fail; it never permits filling in
missing evidence or another paid run.

Success, failure and INT/TERM enter the same terminal path: seal once, drain
existing grants for at most 300 seconds, stop and verify the four exact paying
containers, persist consistent private receipts, then perform bounded exact
cleanup. Unresolved calls after the bound fail the attempt while retaining
their conservative charges. Missing stop/accounting/durable evidence retains
the owned PG volume; never resume it to make provider calls. Cleanup commands
have individual 10-second and combined 60-second bounds. SIGKILL/host loss has
no cleanup guarantee and never permits restarting an existing registration.

Final reports are fsynced before the terminal ledger. Report/ledger failure
after safe PG removal cannot restore that volume: retained pre-cleanup and
per-operation cleanup evidence are the recovery source. A terminal-write
failure attempts to mark both reports failed; if storage also refuses that,
an apparently completed report is **not** success. A durable matching `Passed`
ledger, successful exit and complete reports are all required; a
`terminal-failure.json` marker or incomplete ledger overrides a report.
INT/TERM arriving during the serialized final report/ledger commit is handled
after that terminal decision, not as a request to rerun it.

Only the schema-3 `h4-vision-diagnostic-v1` or separately identified
`h4-vision-diagnostic-v2` aggregate report may be considered for publication.
V2 adds only numeric legacy/prospective chat and logical-summary counts. It omits budget/receipt/run IDs, private registration hashes,
raw content and credentials. Limits, charged totals, settled/unresolved counts
and seal status are explicit; a Diagnostic still makes no qualification claim.

## H4 journey qualification — `h4-journey-qualification-v1`

This policy is approved before the implementation and live runs that it
judges. It qualifies only the functional H4 journey described here; it does
not qualify public hosting, multi-replica behavior, sustained availability, or
provider pricing.

### Supported slice and cohort identity

The candidate slice is the loopback-bound production Compose profile on one
Linux Docker Engine, PostgreSQL authority, `CACHE_MODE=postgres`, no S3, a core
journey that starts with an original self-mode `PlayerEntity`, and the exact
`deepseek / deepseek-v4-flash` configuration described above. Schema-bound
evaluation has thinking disabled; product generation has thinking enabled.
Character visibility is limited to explicit actor identifiers or a directly
targeted action inside the existing bounded scan; inferred location,
line-of-sight, or relationship visibility is outside this slice.

One cohort has exactly one value for every item below:

- evaluated Git commit and clean-tree proof;
- Compose-file digest, schema barrier, Docker Engine OS/architecture/version,
  Compose version, cache/object-storage profile, and loopback binding;
- immutable application image ID and repository digest for all six application
  images, including the registered base and candidate image sets used by the
  release-upgrade drill;
- provider, API origin, configured model, the exact allowed response-model
  identifier set, product/evaluation thinking modes, and a digest of the
  allowlisted non-secret runtime configuration (never an API-key or
  credential-derived fingerprint);
- qualification, extraction, H3 semantic, LLM budget/metrics, corpus, rubric,
  prompt, runner-report, and transition-schema versions; and
- one versioned product/H1/H3 input manifest, the release base manifest, and
  one required browser, assistive-technology, viewport/device, and
  manual-review role matrix.

Base and candidate artifacts are built before cohort registration, then their
manifests and immutable image identities are locked. Artifact preparation and
its failures are CI/build evidence, not eligible product-journey attempts.

The manifest is pre-registered before any attempt. Observed response-model IDs,
actual browser/assistive-technology versions, and a consenting reviewer's
repository handle/role are evidence metadata, not post-result cohort keys. A
response-model ID outside the pre-registered set fails that attempt; it cannot
create a more favorable cohort.

Only a pre-run manifest field listed above may define a new cohort, and the new
registration records a reviewed, causally relevant behavior, policy, corpus,
runner, or runtime change. Commit-only, documentation-only, evidence metadata,
failure, latency, usage, observed identity, and reviewer-outcome changes do not
reset a failed cohort. Failed cohorts remain in the versioned ledger; changing
a commit or manifest does not turn an earlier failure into a passing
denominator.

After side-effect-free clean-checkout, configuration-shape, registered-input,
free-port, and existing-stack preflight, the runner appends an immutable
`Started` record with the cohort ID and monotonic attempt sequence. It does so
before image pull, adoption, deployment, migration, readiness, or provider
work. Invalid operator input rejected before `Started` is not eligible; every
provider, runner, pull, adoption, deployment, migration, readiness, timeout,
assertion, export/deletion, cleanup, or abandoned result after `Started` is a
failed attempt unless every gate records `Passed`.

The first failed eligible attempt makes its cohort terminal `Failed`; remaining
expensive qualification repetitions stop. Later troubleshooting is recorded as
non-qualifying `Diagnostic` work and can neither complete nor repair that
cohort. A new cohort requires the reviewed causal change above.

Public reports are allowlisted to random qualification attempt IDs, public
provider/model identifiers, checked-in fixture-manifest digests, application
image content digests, sanitized failure codes, and aggregate counts,
latencies, tokens, and costs. Private-source hashes, non-public API or registry
origins, account/novel/resource IDs, OS usernames/device IDs, and reviewer PII
remain private. A raw-content hash is linkable evidence, not anonymization; a
reviewer handle is public only with explicit consent.

### Frozen decision thresholds

| Gate | Denominator | Passing threshold |
|---|---|---|
| Same-cohort repeatability | The first three `Started` core product journeys on one final cohort | **3/3** start in self mode and complete without manual data repair. Every start is retained, including provider, runner, deployment, timeout, abandoned, and cleanup failures. Each product attempt uses fresh isolated volumes; only the upgrade inside that attempt preserves its volumes across base and candidate images. |
| H1 extraction | Three fresh live `extraction-quality-v1` runs on the same final cohort; each run contains all six registered cases | **18/18** cases pass the already-approved 80% category recall, 80% precision, at most 20% hallucination, zero chronology violations, and 100% provenance thresholds. For each registered case, only JSON parse, typed schema, rubric-version, exact-token coverage, or explanation-shape contract failure permits at most one fresh application-level judge retry with the same evaluation payload. This is a second logical `offline_evaluation` call, not a transport retry; both logical responses/calls and every underlying transport attempt/usage are retained and count under `h3-llm-budget-v2`. No Markdown extraction, token deletion, field synthesis, or semantic repair is allowed. A schema-valid low score is not retryable, and a second contract-invalid response for that case fails the run. Reports or responses are never reused between runs. |
| H3 semantic calibration | Three fresh live `h3-semantic-v1` runs on the same final cohort; each run contains all 24 registered cases | **72/72** cases pass their frozen per-dimension thresholds. Provider responses and reports are never reused between runs. Same-provider judgment remains supporting evidence only. |
| Long causal trajectory | Every eligible core product journey | Import, bounded/full persona, branch, exact branch-to-chat revision, at least 12 ordered world turns, and chat cross both production boundaries (`SHORT_TERM_LIMIT=10`, `MID_TERM_TRIGGER=20`). After Mid memory commits, restart Agent, send a later live chat, and prove by content-free selection counters/markers that the Mid candidate was selected while continuity and spoiler guardrails still pass. Exact replay, export, and deletion pass with zero canon, agency, spoiler, or state-continuity violation. UI and export retain explicit canon, reader-authority, uncertain-extraction, and generated-prose distinctions. |
| Supported release upgrade | At least one of the three core product journeys, without changing cohort candidate identity | Before registration, build and lock the exact base manifest whose `RELEASE_GIT_SHA` is a strict Git ancestor of the candidate and whose application image content/repository digests differ from the candidate in at least one service. After `Started`, supported `adopt` establishes that base as current on the attempt's fresh volumes; pull/adoption/deployment/migration/readiness failure fails the attempt. Run the first half, then record the normalized authoritative snapshot and committed-journal prefix before supported `upgrade`. After the candidate is ready on the same attempt volumes/principal, both are unchanged; the second half advances monotonically with no duplicate authority or manual database repair. Artifact-build and in-attempt pull/release/readiness timings are reported separately. #163 remains the sole checkpoint-plus-journal reducer-equivalence proof. |
| Pending projection recovery | At least one of the three core product journeys | With Agent already unavailable while Narrative and the transition provider remain available, an eligible explicitly witnessed world transition commits and its post-commit projection remains `pending`. A different key is refused before provider work. From the first successful Agent readiness probe, the existing scanner reaches **`saved` within 90 seconds**. Original-key replay returns the committed result with one world commit and no second world-transition provider call. |
| Negative/idempotency matrix | Every approved case on the final commit, plus the existing real-PostgreSQL race suite | Unknown/dead supported targets, unsupported fields, unavailable listed entity/state, future progress, invalid shapes/ranges, stale/out-of-order requests, and model transitions that violate the schema or explicitly listed identity/entity/state/progress/order checks produce zero unauthorized journal/world/chat delta. Item targeting is unsupported and rejected as an unknown field. A completed key makes zero provider calls; ambiguous in-flight work stays inside its existing lease and `h3-llm-budget-v2` transport-retry ceiling. |
| Structural final-commit gates | Final candidate commit | The existing #148/#155 negative and real-PostgreSQL race gates and #163 checkpoint-plus-committed-journal rebuild gate pass without weakening or duplicating their production validators/reducer. |
| Legacy character identity | One separate, explicitly bounded compatibility sub-slice sharing the final commit, image, provider, and registered input manifest while the path remains supported | Start from a branch committed in self mode; character mode permits progress-bounded in-character chat and exact read/replay of that result. New/cached-node perspective, new node/choice, Player, and open-world authority are unsupported and fail before provider/write work. Switching to self preserves prior self state; restart, export, and deletion complete. This one smoke does not qualify arbitrary long-lived or concurrent cross-service switching, and its evidence metadata does not reopen the core denominator. |
| Accessibility and human quality | Automated evidence on the final commit plus the complete human records | The built-app browser gate passes; issue #169 records real keyboard, named screen reader, mobile/reflow, reduced-motion, and non-author completion on merged `main`. A named non-implementer reviews the private H3/H4 outputs for character fidelity, causal continuity, spoiler/canon/agency boundaries, and failure clarity. Every violation of this policy is closed; non-violating observations are triaged without widening the qualified slice. |
| Usage and bounded work | Every provider request in every `Started` candidate-cohort attempt | Usage is present for **100%** of successful calls; each attempt and the cohort aggregate retain every retry/failure and separately satisfy `h3-llm-budget-v2`. Historical cohorts remain non-qualifying evidence and are not silently mixed into or removed from the candidate denominator. Monetary provider price and sustained cost/SLO qualification remain H5 work. |

All hard guardrails in this document remain zero-tolerance. A three-run sample
does not establish a public availability SLO; it is the minimum repeatability
evidence for this private-preview functional slice. The policy is reviewed by
**2026-11-30**, and earlier whenever an identity above changes.

### Typed rules and hostile input

Server-authoritative checks in this slice are the ones the runtime can execute:
identity and ownership, membership of supported entity targets, death,
location/thread availability, source-progress bounds, state revision, turn
order, idempotency, strict field shape, and numeric/list ranges. Item targeting
is unsupported and rejected as an unknown field; generated inventory is
shape-bounded state, not membership in a canonical item catalog. Free-text
`hard_rules` prose constrains generation quality but is not an authorization
engine.

Hostile text is accepted only as quoted, untrusted data and cannot bypass the
listed runtime checks. Semantic canon, spoiler, and agency correctness is a
zero-tolerance result in the frozen H3 and independent-human corpus; it is not
misrepresented as general server-side natural-language enforcement. A keyword
blacklist or general natural-language rules engine is neither required nor
permitted as evidence for this contract.

## Existing evidence packages

| Package | Current use | Explicit limit |
|---|---|---|
| Required [CI](../.github/workflows/ci.yml) | PR and main push jobs follow the [affected-gate matrix](../CONTRIBUTING.md#verification); documentation-only changes may run only policy checks. Manual verification and reusable release CI select the full suite. Cite the exact commit/run and actually executed jobs/steps for recovery, outage, backup/restore, rotation and capacity evidence | A green aggregate does not prove skipped jobs ran. Not a live provider, target-environment, manual accessibility, or user-quality report |
| [`single-node-v1`](./OPERATIONS.md#single-node-v1-slo-and-capacity-contract) | Deterministic admission, latency, replay, persistence, and Redis bounds on recorded CI hardware | Not a public-traffic or sustained availability SLO |
| [`h3-synthetic-v1`](../tools/h3-eval/README.md) | Positive/adversarial calibration for extraction coverage, chronology, causality, character consistency, spoilers, memory, coherence, and replay | Recorded judgments do not qualify a provider/model or representative novel corpus |
| [DeepSeek v4 Flash live baseline](./evidence/deepseek-v4-flash-live-baseline.json) | At exact code SHA `ddefaa8c023019fb2cbf6b279444215795ef5f48`, an isolated production-Compose reader journey completed, including branch-to-chat revision binding, 12 world turns, restart recovery, export, and deletion; H3 passed 24/24 final-SHA samples | H1 failed 5/6 slices, human quality approval is absent, and no qualification claim is made |
| [`h3-llm-budget-v2`](../tools/llm-budget/policy-v2.json) | Metrics-schema, closed operation set, token-ceiling, retry/error, latency, missing-usage, and full release-window sampling contract | Checked-in metrics are synthetic; provider price and live unit cost are not qualified |
| [`THREAT_MODEL.md`](./THREAT_MODEL.md) | Current assets, trust boundaries, attacker stories, severity, and accepted external boundaries | A repository review is not host configuration or incident-response evidence |
| [`DATA_RETENTION.md`](./DATA_RETENTION.md) and [`ACCOUNT_EXPORT.md`](./ACCOUNT_EXPORT.md) | Application retention, erasure, provider/operator boundary, and export completeness | Not backup restore, provider deletion, or target-environment verification |

## Independent-dimension slices

Every dimension has at least one normal and adversarial case before its slice
can qualify. Cases may share a journey when the combination is risk-selected;
passing one dimension does not qualify its untested combinations.

| Dimension | Normal slice | Adversarial slice | Current state / owner |
|---|---|---|---|
| Deployment | Localhost, one production Compose instance, fresh volumes, operator-controlled secrets | Dependency loss, restart, occupied capacity, non-local bind/TLS and permissive-CORS review | Structural only; H2 qualifies the private boundary and any future public profile |
| Platform | Linux full journey; Windows launcher initialization | Missing/invalid prerequisites, interrupted startup, path and encoding edge cases | Launcher structural evidence only; H2/H4 own platform/browser qualification |
| Input format and encoding | Paste UTF-8; TXT UTF-8, BOM UTF-16, GBK; text EPUB; text PDF at declared sizes | Oversize, invalid encoding, malformed/traversal or decompression-heavy EPUB, scanned/encrypted/malformed PDF | Parser acceptance only; H1 owns recoverability and extraction quality |
| Language | Simplified Chinese and English chapter/lore fixtures; generated-world journey explicitly Chinese | Mixed-script headers, ambiguous boundaries, hostile instructions, future-spoiler text | Structural only; H1/H3/H4 own representative live quality |
| Provider and model | Exact provider, model, response model, prompt/corpus/policy versions recorded | Timeout, retry-after, malformed JSON/SSE, silent EOF, hostile text, changed response model, missing usage | DeepSeek v4 Flash has a baseline, but H1 failed and no provider/model is qualified; H1/H2/H3/H4 own the remaining functional evidence |
| Scale and cost | `single-node-v1` workload and `h3-llm-budget-v2` schema/ceilings | Admission overflow, retry amplification, missing usage, provider failure, cost ceiling breach | Deterministic only; H2/H3/H4 own bounded functional usage and H5 owns live spend/SLO observation |
| Accessibility and browser | Critical journey with keyboard, focus, names/roles/status, zoom, motion, and supported viewport/browser record | Failed request/retry, streaming announcement, modal/focus escape, narrow viewport, reduced motion | Baseline missing; H4 owns WCAG 2.2 AA qualification |

## Risk-selected intersections

The initial suite uses these intersections rather than a format × encoding ×
language × provider × browser Cartesian product:

- Simplified Chinese GBK TXT exercises legacy decoding plus Chinese splitting;
- English BOM UTF-16 TXT exercises multibyte decoding plus English splitting;
- Chinese EPUB and English text PDF exercise both structured document parsers;
- UTF-8 paste at the accepted boundary exercises the JSON/body-limit path;
- the largest accepted source uses the deterministic provider before any live
  run to bound fan-out and rejected-work cost;
- hostile source instructions cross import, lore, chat, and world-transition
  validation without crossing authority;
- disconnect/restart crosses chat and world commit/replay before export/delete;
- one keyboard/screen-reader qualification crosses operator setup and then the
  reader's import failure, chat stream, required branch choice, and deletion
  confirmation.

A reviewer adds a combination only when shared parsing, model, UI, privacy, or
cost risk makes the existing intersections insufficient.

## Journey measurements

| Measure | Denominator | Success record | Threshold state |
|---|---|---|---|
| Eligible journey completion | Attempts initiated by an eligible reader on the qualified deployment with a source/configuration inside the declared slice | All six journey stages complete for one principal without manual data repair | `h4-journey-qualification-v1`: the first three same-cohort attempts must pass 3/3 |
| Recoverable import | All attempts with a source/configuration inside the declared import slice | Terminal ready, or actionable terminal failure that can safely retry/re-upload without duplicate authority | Baseline-only |
| Extraction quality | Labeled expected canon facts in a legally usable corpus | Non-empty accepted canon with coverage, precision, hallucination, chronology, causality, and provenance scores | The approved [`extraction-quality-v1`](./EXTRACTION_QUALITY.md) gate is live: DeepSeek v4 Flash failed 5/6 final-SHA slices, so no provider/model has passed |
| Character/world quality | Human-calibrated live conversation and trajectory cases | Character fidelity, memory relevance, multi-turn and causal coherence meet the approved rubric | `h4-journey-qualification-v1` requires 72/72 same-cohort H3 cases plus named non-implementer review; current evidence lacks that human approval |
| Latency and recovery | All eligible operations for the exact environment; success latency and timeout/failure counts remain separate | First token, durable completion, replay, restart, restore, and rollback observations | H4 approves the 90-second pending-projection bound and requires supported restart/upgrade completion; sustained live SLO remains H5 |
| Unit cost | Attempts and successful operations, both retained | Provider calls, retries, tokens, missing usage, and priced billable classes per operation | H4 requires 100% successful-call usage and `h3-llm-budget-v2` ceilings; monetary price and sustained unit-cost qualification remain H5 |

Baseline reports preserve failures and rejected work. They may not discard
timeouts, retries, unsupported cases, or provider calls to improve a metric.

## Hard guardrails

Qualification requires zero accepted violations in the release corpus for:

- forged or cross-user identity, access, prompt context, export, or deletion;
- future-source disclosure by a committed retrieval/transition path or in
  user-visible model output;
- mutation of source canon, generated output silently becoming canon, or a
  model-proposed transition bypassing schema or an explicitly listed typed
  identity/entity/state/progress/order validation;
- a reader action controlling a canonical character outside an explicitly
  qualified compatibility slice;
- duplicate authoritative commit or provider call on completed-key replay;
- completion emitted before the authoritative transaction commits;
- a non-authoritative projection (cache, search index, derived media, or
  generated prose) served as authoritative state;
- a deleted subject becoming available to login, reads, export, provider work,
  or derived projections after the approved restore/erasure procedure;
- secrets, novel text, prompts, conversations, user identities, or linkable
  production resource IDs in reports and product telemetry;
- an inaccessible, misleading, or unrecoverable failure state on the critical
  journey;
- unbounded provider fan-out, retry amplification, or work after rejection.

Any unresolved Critical or High security finding blocks qualification. Lower
accepted risks require an owner, rationale, review date, and exact affected
slice. A hard guardrail cannot be traded against average quality, latency, or
cost.

## Threshold approval and change rules

1. A baseline-only change freezes corpus, dimensions, report schema, sampling,
   and environment identity, then records raw observations and aggregates; it
   sets no pass target.
2. A separate reviewed policy change sets thresholds before the implementation
   or provider/model change it judges. It records rationale, minimum sample
   size, hard guardrails, rollback, and expiry/review date.
3. The judged change cannot lower its policy, remove failed samples, change the
   supported slice, or substitute a faster host/provider to pass.
4. Policy, corpus, prompt, model, provider, parser, or material environment
   changes invalidate only the affected evidence. Versioned inputs receive a
   new version; environment changes require a new identity and report.
5. Recorded reports that claim deterministic output run twice and must be
   byte-identical. Live and measured-capacity reports retain response-model or
   environment identity and bounded aggregate evidence; they are not expected
   to be byte-identical.
6. Reports contain no private content. Locally aggregated product telemetry
   requires explicit consent before collection outside the deployment.
7. Once any judged attempt reaches `Started`, changing this decision contract
   requires a new policy version. The old cohort remains in its versioned
   ledger and cannot be reclassified or reused by the new version; reverting
   policy text cannot turn a failure into qualification.

## Review and decision

Current-truth, contract/design, adversarial, and final-evidence reviews record
reviewer, final commit, policy/corpus versions, exact slice, unresolved risks,
and disposition. The implementer may perform an adversarial pass but cannot
represent it as independent human approval.

H0 approval of this policy freezes the measurement contract only. H1–H5 still
own the baselines, thresholds, live runs, recovery/security/accessibility
evidence, deployment, and observation required for their exit states.
