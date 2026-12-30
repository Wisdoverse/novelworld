# Operations Runbook

Version: **`operations-v1`**. This is the minimum production-readiness
**partial slice** for the private self-hosted profile: health checks, the
playbook index, ownership, Prometheus collectors, a Grafana dashboard, and
alert rules and optional operator webhook notifications. The remaining H2 subset —
journey SLIs, the initial SLO/error budget, and operational paging — is explicitly
**not yet landed** (ROADMAP H2 scope and H5 own that work).

## Service map and health checks

For model connection failures, verify the selected provider, region and API/plan
Key against [LLM provider configuration](./LLM_PROVIDERS.md). Settings switches
require a freshly entered Key. A successful bounded probe proves connectivity,
not live model quality or remaining subscription quota.

For missing cost estimates, check the exact metric provider/model against the
[official pricing snapshot and overrides](./LLM_PRICING.md), then Prometheus
availability/retention. Native currencies need no exchange rate. Unknown prices
and missing usage are distinct from zero cost; a subscription quote is not an
account bill. Invalid price configuration fails User Service startup; remove
the conflicting override and recheck `/ready` rather than changing Diagnostic
budgets or frozen evidence.

| Surface | Probe |
|---|---|
| Gateway | `/live`, `/ready`, `/health` on the gateway port; `/metrics` (Prometheus text, internal only) |
| Edge | nginx `/nginx-health` |
| Services | per-service `/health` + `/ready` (see each `interface/http`), docker healthchecks |
| Data | PostgreSQL health always; Redis health only when persisted `CACHE_MODE=redis` |

`infra/ops/health-checks.sh` reads the persisted cache mode, derives the same
Compose profile/URL selection as the launch and release tools, probes the gateway
and edge endpoints (through the published nginx edge) and every required container's health, fails
non-zero naming each failing check, and prints a bounded tail of recent
ERROR log lines (structured stdout via `docker compose logs`). The
PostgreSQL mode fails if Redis is unexpectedly running; Redis mode fails on a
missing/placeholder credential or an unhealthy Redis container. No credential is logged. The
per-service `/health` and `/metrics` endpoints are the hand-debugging
surface, not scripted probes. Cron example:

```bash
*/5 * * * * /srv/novelworld/infra/ops/health-checks.sh http://127.0.0.1:80 >> /var/log/novelworld-health.log 2>&1 || true
```

This health probe does not send notifications. The optional Alertmanager overlay
routes Prometheus alerts. The operator still owns receipt and response.

## Playbook index

- **Bad release / dependency failure** — [`bad_release_drill.sh`](../tests/e2e/bad_release_drill.sh) is the
  practice; the recovery is rollback via `infra/docker/release.sh`
  ([`SECURITY.md`](../SECURITY.md) Release Rollback).
- **Secret rotation** — [`SECURITY.md`](../SECURITY.md) Secret Rotation + its e2e drill.
- **Provider outage** — fail-closed import, retry after the provider
  returns; [`provider_outage_drill.sh`](../tests/e2e/provider_outage_drill.sh).
- **Backup / restore** — [`BACKUP_RESTORE.md`](./BACKUP_RESTORE.md) drills A/B/C; RTO ≤ 30 minutes.
- **Overload** — the landed admission controls: nginx per-client rate limit
  plus gateway `RATE_LIMIT_RPS` ([`SECURITY.md`](../SECURITY.md)); capacity contract and
  503 assertions in [single-node-v1 capacity contract](#single-node-v1-slo-and-capacity-contract).
- **Log contract** — [`log_contract.py`](../tests/e2e/log_contract.py) checks the §14.1 shape and
  trace propagation and request outcome fields.
- **Capacity profile** — [single-node-v1 capacity contract](#single-node-v1-slo-and-capacity-contract) Run locally section; the recorded CI run is
  the qualification gate.

## Log levels and incident lookup

All five Rust processes emit JSON to stdout. Set `RUST_LOG` in `.env` to tune
verbosity at the next service recreation; Compose defaults to `info`. For a
focused investigation, use `RUST_LOG=info,novel_service=debug` (replace the
module target for another service). `reqwest` and `tower_http` remain disabled
because their default traces can contain full URLs. Restore `info` after the
investigation. `debug` can be high volume and is not a privacy exception.

The base and optional monitoring Compose services use Docker's `local` logging
driver, including Redis and local embedding profiles. Its default rotation
retains up to five 20 MB files per container (with compression); older logs
are discarded. `docker logs` and
`docker compose logs` remain available. Existing containers pick up this
setting when recreated. See [Docker's local driver reference](https://docs.docker.com/engine/logging/drivers/local/).

The public Nginx edge emits JSON request outcomes with status and upstream
timing, but no raw URI, client IP, Referer, or User-Agent. Its `trace_id`
comes from the Gateway response and can be empty for requests stopped at the
edge. The frontend Nginx does not duplicate access logs. Both Nginx error logs
use `crit`: lower-severity upstream errors automatically include the original
request line and client address. Critical errors can still carry request
context, so restrict Docker log access and treat the retained logs as
sensitive. Use the edge status and upstream timing for routine failures.

- `ERROR`: a failed operation or HTTP 5xx; investigate using `trace_id`,
  `route`, `status`, and nearby fixed error codes.
- `WARN`: degraded or retried work, including HTTP 429. Normal client 4xx
  remains `INFO` and is searchable by numeric `status`.
- `INFO`: lifecycle and normal request completion. `DEBUG`: bounded internal
  decisions needed for a focused investigation.

For a failed novel import, `error_code` is the public-safe category. The
associated provider-rejection `WARN` records `provider_http_status` for common
upstream 4xx responses. HTTP `402` indicates an account-balance problem;
verify the provider account before asking the reader to re-import. A locally
rejected oversized response does not claim an upstream HTTP status. Never log
the provider response body or credentials.

Completion `elapsed_ms` ends when response headers are produced; it excludes
the rest of a streaming response. `route` is an Axum template or `unmatched`,
never the raw path. Caller trace IDs are bounded and sanitized at every HTTP
ingress. Keep credentials, email, names, novel content, prompt/response bodies,
raw URLs, query strings, and arbitrary headers out of application logs at every
level. The Nginx critical-error limitation is described above.

For a recent error on the local host, inspect the service's structured output:

```bash
docker logs novel-novel-service --since 30m 2>&1 \
  | jq -c 'select(.level == "ERROR") | (.spans // [] | map(select(has("service"))) | .[-1] // {}) as $ctx | {timestamp,service: $ctx.service,trace_id: $ctx.trace_id,fields}'
```

Use the same `trace_id` with `docker logs` for the Gateway and the downstream
service. Internal calls between services keep the request's `trace_id`,
including the Gateway account-export fan-out. Startup background work runs
outside a request, so its `trace_id` is empty. Cached Gateway readiness checks
are shared across requests and send no trace ID.
This is local, rotating log inspection; a central collector, archive
retention, and paging integration are not yet qualified for the supported profile.

Both `/ready` and `/health` return HTTP 200 with `healthy` when all four
downstream `/ready` probes succeeded and HTTP 503 with `degraded` otherwise.
The Gateway reuses either result for one second from completion of the probe
group. Individual probes can finish earlier, and a dependency can change
before the cached result expires. `/live` reports Gateway liveness independently.

## D20 rules blocked by reading progress

`422 game_rules_unavailable_at_progress` means a v1 template cites chapters
beyond the reader's current progress. Novel Service and Narrative Service
preserve this content-free rejection; it is not a dependency outage. V2 chapter
references are provenance only, not an unlock gate; v2 still requires a ready
novel and positive progress, and all narrative context and hard-rule guards
remain enforced. Continue reading before requesting v1 rules again, or
disable the advanced option to enter in narrative mode. Do not change reading
progress administratively or regenerate a ready template to bypass visibility.

The frontend displays this condition in Chinese and does not automatically
retry it. A genuine transport failure still returns `503 service_unavailable`.
The deterministic browser reproduction is
`pnpm exec playwright test e2e/advanced-rules.spec.ts` from `frontend` after a
frontend build; it uses fixtures and makes no provider calls.

### Advanced rules rollback and recovery

Unsetting either Laya setting stops new classifier calls and selects template
fallback for new advanced turns; frozen decisions are unchanged. Before rolling
back application code, disable new advanced-template requests. Template storage
and world-turn resolution columns are additive, but older binaries do not
understand advanced metadata and cannot safely read v4 timeline transitions.
New advanced profiles also require a compatible reader. Once a v4 turn commits,
narrative and advanced timelines may contain canon event timestamps, and
advanced scores may have evolved. Do not strip fields, rewrite scores, or
relabel transitions. Restore service by forward-deploying a compatible release;
there is no down migration, and the immutable template format does not change.

### Ambiguous world-action responses

The reader polls the original turn key with a read-only confirmation request.
Narrative reads the saved progress for this check. If the progress row is
missing, confirmation leaves it missing.
A durably failed row unlocks only after the latest world refresh succeeds;
unknown, active, and committed-pending outcomes retain the original key.
Confirmation must not be retried as a generation request. Use the separate
explicit resume only when the original action still needs processing.
Narrative transition rejections emit a `WARN` with
`failure_code=invalid_transition`, `rejection_class` (`json` or `semantic`),
and a fixed `rejection_category`, such as `actor_selection`,
`thread_reference`, or `attribute_change`. Unrecognized errors use
`unclassified`. These fields contain no provider text or entity references.
Use the request's `trace_id` to correlate nearby logs. Older logs without
this field do not identify the rejection category.

## Ownership and escalation

The private self-hosted profile has a single operator (the deployment owner,
as recorded in the [deployment profile decisions](./ARCHITECTURE.md#deployment-profile-decisions)).
The operator owns detection and response. There is no on-call rotation or paging.
The vulnerability-reporting channel in [`SECURITY.md`](../SECURITY.md) is for
security reports, not operational escalation; incidents are the operator's
to triage against this runbook.

## Monitoring

Optional overlay: `docker compose -f docker-compose.yml -f docker-compose.monitoring.yml up -d`
with `GRAFANA_ADMIN_PASSWORD` set. Prometheus scrapes the gateway and the
four services, evaluates [`alerts.yml`](../infra/monitoring/alerts.yml), and
Grafana serves the provisioned NovelWorld Overview dashboard on
`GRAFANA_HTTP_PORT` (default `127.0.0.1:13000`). The alerts:

- **InstanceDown** (critical) — a service stopped being scraped;
  restart it, then run the health checks.
- **GatewayRateLimitRejections** (warning) — the gateway's own 429s above
  5%; check `RATE_LIMIT_RPS` and single-node-v1 capacity contract. **Known gap:** the nginx edge's
  per-client 429s never reach the gateway, so they are not visible here.
- **HighErrorRatio** (warning) — gateway 5xx above 2%; go to the
  bad-release or provider-outage playbook.

`infra/monitoring/drill.sh` verifies the profile: the rules are valid and
provably fire (promtool unit tests), every target scrapes, the
instance-down alert fires and resolves against a live service stop/start,
and Grafana serves the dashboard.

### Gateway request accounting

`http_requests_in_flight` counts active Gateway metrics middleware calls. It
rises when the middleware starts and falls when the response returns or the
call is dropped. A future dropped before polling never enters the middleware.

`http_requests_total` and the sample count of
`http_request_duration_seconds` advance when the middleware returns a response,
including error responses. Cancellation before that point contributes to
neither metric. The accounting ends at response return, even if a response
body is still streaming.

### Optional operator notifications

Add [`docker-compose.alerting.yml`](../docker-compose.alerting.yml) after the base
and monitoring files to send alerts through Alertmanager. The existing monitoring
command works without this overlay or its configuration variable.
The single deployment operator owns the receiver and incident response.
There is no on-call rotation or automatic paging integration.

1. Copy [`alertmanager.example.yml`](../infra/monitoring/alertmanager.example.yml)
   to a private host directory outside the checkout. Keep the parent directory
   mode `0700`. Make the file readable by the container's `nobody` user. Mode
   `0644` inside that private directory supports the file-only bind mount.
2. Replace the reserved example URL with an authorized HTTPS endpoint that accepts
   the standard Alertmanager webhook payload. Alertmanager does not expand
   environment variables in this file. Keep receiver credentials there.
3. Set `ALERTMANAGER_CONFIG_FILE` in `.env` to the file's absolute path.
   Keep `GRAFANA_ADMIN_PASSWORD` configured for the monitoring overlay.
4. Check the configuration before starting notifications:

   ```bash
   docker compose -f docker-compose.yml -f docker-compose.monitoring.yml \
     -f docker-compose.alerting.yml run --rm --no-deps --entrypoint amtool \
     alertmanager check-config /etc/alertmanager/alertmanager.yml
   ```

5. Start the two services after the check:

   ```bash
   docker compose -f docker-compose.yml -f docker-compose.monitoring.yml \
     -f docker-compose.alerting.yml up -d --wait prometheus alertmanager
   ```

Alertmanager publishes no host port. Its dedicated bridge includes only Prometheus
and Alertmanager. Prometheus also joins the application network to keep its scrapes.
The overlay mounts the Alertmanager configuration read-only.
Docker rejects missing files instead of creating directories. Its named volume
retains notification history and silences across recreation. Keep that volume
when disabling notifications. Removing it resets duplicate suppression and silences.
After changing the file, recreate Alertmanager to load the replacement inode.
Keep configuration and error output private.

The example groups alerts by name, job and severity. The first notification waits
30 seconds. Critical alerts wait 10 seconds. Group updates use a five-minute
interval. Unchanged alerts repeat every four hours, or hourly for critical alerts.
Unknown severities reach the root receiver. Resolved alerts send a recovery message.
Each webhook attempt has a 10-second timeout. The HTTP client does not follow redirects.
Transient failures can retry within the group interval, then on later intervals.
Use the [upstream configuration contract](https://prometheus.io/docs/alerting/latest/configuration/)
when changing these settings.

Retries, lost acknowledgements and reminders can produce repeated requests.
The receiver must use `groupKey` and alert fingerprints to correlate incidents.
A successful HTTP response proves endpoint acceptance, not human receipt.
The example caps each payload at 100 alerts. A nonzero `truncatedAlerts` value
means the payload is incomplete. Current rules send service names, internal
addresses, severity and runbook summaries. They send no reader IDs or story text.
Do not add private content to alert labels or annotations.

Run `python3 infra/monitoring/notification_drill.py` to check configuration,
notification retries, timeout handling, duplicate suppression across restart and
recovery messages. It pulls missing pinned images and starts four disposable
containers on two internal networks without host ports. Install Linux `iproute2` first.
The existing inventory guard requires a local Linux Docker engine and matches
its bridge to the host routes. Remote contexts, Desktop proxies and rootless
engines fail this check. The drill selects two private `/28` subnets after checking
Docker subnets and all host routes. Its metrics fixture cannot reach the
Alertmanager API. It sends synthetic alerts to a separate receiver fixture and
removes its containers, volumes and networks.
Required Production Compose Smoke also runs this check. It does not prove
operator adoption, real recipient delivery, paging, journey SLOs or H5 acceptance.

To disable delivery, stop Alertmanager with all three Compose files, then recreate
only Prometheus with the base and monitoring files. Retain `alertmanager_data`.
Check Alertmanager readiness and notification-failure metrics when delivery fails.
A broken notification channel cannot reliably report its own failure through itself.

### Current retained import state

Run `bash infra/monitoring/drill.sh --rules-only` to check the alert and
import-state expression fixtures without a running monitoring profile. This
check also runs in the required Production Compose Smoke job.

The dashboard shows the current retained `novel_import_jobs` counts for
`pending`, `in_progress`, `failed`, and `completed`. Retries and reclaims remain
one retained job. A successful empty-table observation is four valid zeros. The
count panel appears only when the observation succeeded and the matching
`novel-service` target is up. The status panel shows `Observed` for a successful
observation, `Unknown` when collection failed on a healthy target, and `No data`
when the observation is absent or the target is down. Neither panel carries a
previous value forward or converts missing data to zero.

The oldest-job panel shows `novelworld_import_job_oldest_age_seconds` for
`pending`, `in_progress`, and `failed`. It uses the same observation and target
gate. The query rounds age down to whole seconds. It measures the difference
between the PostgreSQL statement clock and the oldest retained job's immutable
`created_at`. Retry and reclaim do not reset this origin. The value includes
time before the current state. It is not time spent in that state.
Completed jobs have no age series. An empty state has zero age only when the
query succeeds. A future unfinished-job
timestamp or an age outside the integer range makes the entire observation
unknown. Database clock correction can change age. These are not monotonic
durations, readiness latency or a registered import success rate.

Prometheus keeps its existing 15-second scrape interval. The observation uses a
one-second PostgreSQL statement timeout, a two-second response-future deadline,
and a five-second minimum start interval with one admitted future per process.
The response-future deadline is not proof that PostgreSQL work or rollback has
ended. Cancellation retains the start budget. The server timeout bounds each
scan and the admission budget limits subsequent starts. These
limits are per process, not fleet-wide. The metrics add only the fixed `status`
label to four count and three age series. The observation flag has no custom label.
Prometheus supplies `job` and `instance`. Do not add job IDs, users, titles,
source keys, or failure text.

These values describe current retained owner state, not a registered cohort,
readiness latency, completion rate, or SLO. Use the existing
[failed-import guidance](#log-levels-and-incident-lookup) for triage.

## Agent chat history query measurement

The first-page SQL query used a synthetic authenticated scope on PostgreSQL
18.6 at `1329d1bc`. The target scope contained 100,000 messages in 50,000
completed turns. Each turn had two messages with the same timestamp.
Two adjacent scopes contributed 45,000 interleaved messages.

The prepared production query returned 50 rows over a local Unix socket.
The primary path used the expected reading context at chapter 50.
The unguarded path also checked the plain-message digest. A separate oracle
matched every projected value and its order on both paths and their next pages.
It also matched a page boundary inside a turn pair, a rewind, and a sparse
reader identity. The fixture covered a future chapter and missing persona
watermarks.

After warm-up, the default guarded plan used the existing character and user
index, two parallel workers, and an incremental sort. It emitted 318 message
rows across three index scan loops and recorded 1,306 shared buffer hits.
The unguarded plan emitted 67 message rows from the same index and recorded
266 shared buffer hits. Both returned 50 rows with zero shared-block reads.
The rewind and sparse reader controls used broader scans.

The trial retained all existing indexes and added the complete history order
for each character, user, and novel. The guarded query kept its original plan.
The unguarded query used the trial index and eliminated the incremental sort.
Its sampled plan emitted 66 message rows and recorded 258 shared buffer hits.
The trial index occupied 18,006,016 bytes. The existing leading index occupied
10,018,816 bytes.

Each first-page path and variant in the table has 400 samples. The baseline
and trial sessions alternated in balanced blocks after ten warm-up calls per
session. Times are milliseconds. Pooled p95 uses the nearest rank.

| Path | Run | Median | Pooled p95 | Maximum | Median session p95 | Session p95 range |
|---|---|---:|---:|---:|---:|---:|
| Guarded | Initial baseline | 63.575 | 109.947 | 171.727 | 101.339 | 55.112–163.381 |
| Unguarded | Initial baseline | 3.439 | 11.614 | 30.099 | 9.787 | 3.377–18.741 |
| Guarded | Paired baseline | 60.129 | 111.735 | 186.552 | 101.022 | 75.197–129.878 |
| Guarded | Paired trial | 62.508 | 115.512 | 287.618 | 100.453 | 77.540–135.071 |
| Unguarded | Paired baseline | 2.218 | 9.196 | 26.038 | 6.307 | 1.771–15.246 |
| Unguarded | Paired trial | 2.887 | 10.152 | 42.962 | 7.805 | 2.931–15.118 |

The median trial-to-baseline ratio of adjacent session p95 values was 1.051
for guarded history and 1.112 for unguarded history. The guarded ratios ranged
from 0.748 to 1.454. The shared 12-CPU host had a load average of 153 to 195 during the read runs.
CPU pressure stayed above 94%.
The trial did not demonstrate the 30% p95 improvement target.

The paired write sample timed two message inserts and commit for an existing
turn. With 400 samples per variant, p95 was 33.440 ms on the baseline and
45.960 ms with the trial index. The sampled inserts had different full-page
image counts. Among seven matched pairs without full-page images, median WAL
was 1,262 bytes on the baseline and 1,566 bytes with the trial index.

Keep the existing schema. This study measures PostgreSQL first-page work
and latency under a synthetic load. HTTP authorization, application latency,
production capacity, and long-term write throughput remain outside this
measurement. [Measurement issue](https://github.com/Wisdoverse/novelworld/issues/756).

The follow-up rewrote the paginated persona bound without adding an index.
On two fresh PostgreSQL 18.6 fixtures, guarded SQL pooled p95 fell from
144.112 to 11.322 ms and from 152.047 to 12.862 ms, with 400 prepared calls
per arm on each cluster. The independent oracle matched all 16 ordered
cases. The unguarded page median grew by 1.54 and 1.26 ms in separate
sessions. In two same-session alternating cohorts of 800 calls per side,
unguarded p95 improved or held near parity.

The recent-message query stays separate. Using the page query to fetch the
ten most recent messages raised pooled p95 from 11.240 to 12.401 ms and
from 11.918 to 13.267 ms (10.3% and 11.3%). Changing only the page query
reduced pooled p95 in the mixed workload from 120.457 to 93.939 ms and
from 93.091 to 66.951 ms with 160 calls per arm on each cluster. These measurements cover local
synthetic SQL and exclude application and provider latency.
[Follow-up measurement](https://github.com/Wisdoverse/novelworld/issues/974).

## Agent permanent memory query measurement

The self-mode prompt query was measured at `681ff14209d0` on PostgreSQL
18.6. Two logged copies of the migrated table each held 111,226 synthetic
rows. They retained the existing indexes, checks, and foreign keys.
The trial added one partial B-tree for each eligible permanent memory
class. The keys follow the scope and bucket order, with chapter last.

The prepared repository query used a local connection with forced generic
and custom plans. Each read case used 11 alternating blocks of 20 measured
calls per arm after warm-up. An independent oracle matched every returned
field and its order on full progress, a deep rewind, and empty results.
The fixture included tied timestamps, foreign scopes, and quarantined
UUIDv4 importance-7 legacy rows.

The table reports full-progress client times in milliseconds. Each arm
has 220 calls per case. Pooled p95 uses nearest rank.

| Journey rows | Plan | Baseline p50 | Trial p50 | Baseline p95 | Trial p95 |
|---:|---|---:|---:|---:|---:|
| 10,000 | Generic | 16.925 | 0.505 | 35.307 | 9.507 |
| 10,000 | Custom | 17.543 | 1.176 | 36.004 | 7.343 |
| 100,000 | Generic | 146.952 | 0.424 | 194.778 | 4.158 |
| 100,000 | Custom | 149.262 | 1.460 | 216.740 | 13.667 |

At 10,000 rows, full-progress p95 fell by 73% under the generic plan and
80% under the custom plan. Median paired p95 ratios were 0.106 for both
plans. The generic ratio ranged from 0.018 to 1.162. The custom ratio
ranged from 0.050 to 0.572. At 100,000 rows, the pooled p95 speedups were
47× and 16× against the 100× target. The 50-row rewind had inconsistent
tails. Its generic pooled p95 rose from 9.126 to 12.150 ms. Its custom
pooled p95 fell from 3.819 to 2.917 ms. Six paired custom blocks favored
the baseline by more than 20% and 0.1 ms.

The generic full-progress plan at 10,000 rows recorded 2,057 shared
buffer hits on the baseline and eight on the trial. Both recorded zero
shared-block reads. The trial kept the chapter bound in the index
condition on rewinds. At 10,000 rows, the generic rewind still touched
136 shared buffers. The later chapter key can still require scanning
most index pages in scope when the reader rewinds.

The indexes added 11,698,176 bytes. Ordinary builds took 242 ms and
57 ms on the tmpfs fixture. Across 220 autocommit journey inserts per
arm, pooled p95 rose from 2.312 to 7.422 ms. The median paired p95 ratio
was 0.90, and the range was 0.26 to 21.89. The 11 matched insert plan
pairs had zero full-page images. Median WAL rose from 935 to 1,071
bytes per sampled insert.

CPU pressure ranged from 74% to 86% on the shared 12-CPU host. The
10,000-row full-progress read cleared the 30% target in both plan modes.
Keep the existing schema pending migration review. The 50-row rewind
and write tails need another measurement under lower CPU contention.
The study covers local database work on synthetic data. Chat latency,
production throughput, and concurrent build cost need separate measurements.
[Protocol, plans, raw samples, and reproduction instructions](https://github.com/Wisdoverse/novelworld/issues/831).

## Agent summary input preparation

An optimized local run compared the borrowed formatter with `b2e6795` across
ten synthetic input shapes and 12 matched blocks per shape. Each call validated
a committed message window and formatted its summary input. An independent
reference matched every output digest and length.

Median paired thread CPU speedups were 2.02× for ordinary English and 2.61×
for ordinary Chinese. At the synthetic four-byte limits for both roles, the
median paired speedup was 3.19×, with individual ratios from 0.47× to 4.68×.
Allocation requests fell from 78 to 14 per input. Cumulative allocated bytes
fell from 1,805,537 to 193,684 per input.

The measurement covers local input preparation. PostgreSQL, provider calls,
publication, and end-to-end latency require separate evidence.
[Measurement issue](https://github.com/Wisdoverse/novelworld/issues/851)

## First world turn timing

A separate local route screen used the two-chapter capacity fixture on
PostgreSQL with eight concurrent lanes and 12 alternating pairs, each with a
fresh environment per arm. At 20 pool connections, the candidate reduced
ordinary progress GET checkouts from six to four and preserved all six SQL
statements and their separate autocommit snapshots. Pooled p95 fell from
7.892827 to 7.133679 ms (9.6182%), below the 10% gate. The median paired p95
ratio was 1.0816×, with seven wins in 12 pairs and both order medians above
one. At two connections, ordinary GET p95 fell 20.4493%. No control triggered
a repeat. The screen rejected the candidate before a whole-turn trial.
[Local measurement #1028](https://github.com/Wisdoverse/novelworld/issues/1028).

[Local measurement #1062](https://github.com/Wisdoverse/novelworld/issues/1062)
compared the observing proxy with direct Novel calls in eight alternating pairs
of the synthetic first-turn fixture. Pooled provider-excluded p95 was
163.759 ms through the proxy and 102.300 ms direct, with direct lower in all
eight pairs (1,600 measured turns per path). The preregistered trace, durable
completion, replay, conflict, and late-rewind controls passed. An offline
verifier correction separated foreground returns from later observations and
recognized the rewind PUT. The first pair retained its interruption and all
original samples. The difference measures the observation path under shared
local load. It cannot isolate a network hop or establish a product speedup,
live-provider performance, or qualification.

[Local measurement #1074](https://github.com/Wisdoverse/novelworld/issues/1074)
could not attribute the direct path's latency to individual phases. In
scored batch 3, lane 7, the mock provider's recorded duration exceeded the
caller's generation span. The instrumented arm stopped after 144 checks,
before saving the overrun size. A loopback test showed that the caller can
finish before the mock records its response. The remaining 14 positions
were descriptive controls only. They cannot restore the comparison.

[Local measurement #1084](https://github.com/Wisdoverse/novelworld/issues/1084)
moved the mock endpoint before the response body. All 11,424 service checks
passed. The pooled residual p95 ratio of 0.78765 and the reverse-order median
of 0.77027 failed the distortion limits. Holding nine outer spans and three
nested progress aggregates fixed in each recorded lane gives a conditional
p95 floor of 141 ms. Neither the stock latency nor a production speedup
follows from this instrumented run.

The [synthetic hosted run](https://github.com/Wisdoverse/novelworld/actions/runs/46771473779)
used release services from `9ef74fb` and an observing proxy between Narrative
and Novel. Each batch opened eight fresh timelines. The run excluded one
warm-up batch and measured 25 batches at concurrency eight. Each of the 200
measured turns reached source chapter 2 and made one provider call and seven
Novel progress reads. Two reads preceded generation. The first two after
generation were the precommit source and identity checks.

| Measurement | Nearest-rank p95 |
|---|---:|
| Request time minus its measured stub handler interval | 190.309 ms |
| Target for a 30% reduction of that residual | 133.216 ms |
| Residual minus the larger measured precommit proxy span per request | 179.578 ms |
| Separate stock capacity control with a one-second stub hold | 1.127 s |

The subtraction changed pooled p95 by 5.64%. The median batch p95 ratio was
0.951. The proxy changed the Novel HTTP transport. The subtracted spans
exclude the caller-to-proxy path and cannot account for changes in queueing
under concurrency. This sensitivity calculation did not establish a causal
speedup or demonstrate the target. Production retains both reads.

All 208 turns, including warm-up, committed once and advanced one step.
Eight replay and conflicting-key checks passed with zero additional dispatch.
A rewind during held generation prevented commit.
[Measurement issue](https://github.com/Wisdoverse/novelworld/issues/758).

A separate local release comparison on migrated PostgreSQL used 12 pairs
with fresh fixtures per arm. At 262,144 bytes, the saved-progress route
scored 360 requests per arm. Pooled p95 fell from 8.393798 to 6.239384 ms
(25.67%), below the 30% threshold. At 4,194,304 bytes, saved-progress p95 fell
from 38.735667 to 5.646622 ms. The runtime change was rejected.
[Local measurement #1020](https://github.com/Wisdoverse/novelworld/issues/1020).

The local whole-turn run used four pairs with 200 scored requests per arm
per pair. Candidate batch 11, slot 7 in the first pair made eight progress
reads, invalidating the comparison. Each of three separate proxy runs on
the unmodified baseline used one unheld control and one held schedule.
The control made seven progress reads at return and after drain. The held
schedule overlapped foreground work with projection recovery and made eight
reads at return and nine after drain. Each schedule made one generation call
and committed one turn.

## Single-node-v1 SLO and capacity contract

This contract decides whether NovelWorld's current single-node production
topology is sufficient. It does not predict internet-scale traffic and does not
authorize infrastructure merely because a test is green.

### Applicability

`single-node-v1` explicitly selects `cache_mode=redis` and runs one production
Compose instance of Gateway, each Rust service, PostgreSQL, Redis, Nginx, and the
deterministic test-only LLM provider. It is not evidence for the minimum
`CACHE_MODE=postgres` profile.
The capacity load enters through Gateway's loopback port so Nginx's intentional
20 requests/second per-client abuse limit is not mistaken for application
capacity. Existing production smoke checks continue to verify Nginx itself.

The CI report records host/cgroup CPU and memory limits, platform, commit,
policy version, every raw latency sample, provider call/active/peak counts, and
each pass/fail predicate. It must contain no bearer token, password, provider
key, database password, or Redis password.

### Workload and objectives

| Surface | Versioned workload | Objective |
|---|---|---|
| Import | Three distinct users release >=16 KiB TXT uploads together | Each receives either 202 within 1 s or typed `429 upload_capacity_busy` within 1 s. At least one is accepted; every accepted novel becomes ready within 120 s. Any observed 429 owns no persisted novel and adds no provider work. Fixture retries use a bounded local one-second backoff; upload 429 does not require the parser-overload 503 header. The runner records whether overload was observed and does not infer parser concurrency from completed upload responses. |
| Agent stream | Nine distinct users release one SSE chat turn together; the provider holds stream setup for 1 s | Eight commit; p95 first event <=2.5 s; one receives retryable 503 within 1 s; provider stream peak is eight. |
| World turn | Eight independent first turns release together; the provider holds generation for 1 s | All eight commit exactly once; p95 completion <=3 s; every timeline advances 0 -> 1; provider world-turn peak is eight. |
| Failure/replay | The provider returns one invalid world transition | No state advances; retrying the same UUIDv4 idempotency key commits once; a completed replay is byte-identical and adds no provider call. |
| Database-backed read | One timeline contains 100 committed world turns; eight closed batches issue 128 reads at concurrency 16 | 100% return the 100-turn state and journal; p95 <=750 ms. |
| Redis projection | One character has 60 committed chat turns | PostgreSQL contains all 120 messages; after projection settles Redis contains exactly the newest 50 messages and `MEMORY USAGE` is <=256 KiB. |

The profile uses nine authenticated users and nine independent novels so
per-user admission cannot make shared-capacity results look better than they
are. Fixture creation and warm-up are excluded from latency samples.

### Measurement rules

- Concurrent work uses a barrier and starts timing at the shared release.
- Read load is eight closed batches of 16, preventing a client-side queue from
  hiding latency through coordinated omission.
- p95 is nearest-rank: sorted sample `ceil(0.95 * n) - 1`.
- Expected 503 overload responses are asserted separately and never counted as
  successful in-profile requests.
- Provider delay is test-only and exactly 1,000 ms for stream/world phases; the
  report preserves raw end-to-end latency instead of subtracting that delay.
- HTTP success is insufficient: the runner checks committed turn numbers,
  journal size, exact replay, provider call deltas, PostgreSQL rows, and Redis
  length/memory.
- Every run starts with empty PostgreSQL and Redis volumes and unique fixture
  identifiers. CI always tears the stack down.

The existing first-event sample measures the first nonblank SSE line, which can
be a keepalive or metadata. The completion sample measures stream EOF. Those
fields and the `single-node-v1` thresholds remain unchanged.

The additive `stream_observations` phase uses `chat-stream-observations-v1`.
It records one content-free sample per attempted chat before the capacity
predicates run, including HTTP rejection and transport failure. Each sample
contains the HTTP status (`0` denotes a local transport failure), transport
outcome, `first_content_seconds`, `commit_ack_seconds`, and `replayed`.
Both times start at the shared release. Content requires a complete `delta`
frame with nonempty string content. Commit acknowledgement requires a complete
`done` frame for the requested turn with `committed: true`. Replay is known only
when that acknowledgement supplies a Boolean replay flag.

Unobserved boundaries remain null. An error or disconnect preserves earlier
observations. Without a valid acknowledgement, completion remains unconfirmed;
Agent may still commit after the client disconnects. These samples measure
client receipt, not rendered text or exact database COMMIT time. They add no
target or pass verdict. The deterministic provider cannot establish an SLO or
error budget for a live provider.

### Grounded chat first-content measurement

The [grounded chat study](https://github.com/Wisdoverse/novelworld/issues/763)
measured the stock Agent path in 25 batches of eight fresh committed streams
on one hosted Production Compose runner. The client timed the first nonempty
SSE content delta from the shared release. After excluding one warm-up batch,
the 200 samples had a nearest-rank p95 of 1.101 s. Batch p95 values ranged from
1.076 to 1.123 s. Each batch also verified one separate overload rejection,
eight provider stream calls, and eight completed turns with 16 persisted
messages. The separate stock capacity gate passed in the
[same hosted job](https://github.com/Wisdoverse/novelworld/actions/runs/46786588570/job/143142920051).

The synthetic provider holds every fresh stream for 1.000 s before emitting
content. A 25% reduction from the measured p95 would require 0.826 s, below
that floor. Even removing all other latency would reduce this p95 by at most
9.17% with the hold in place. The study retains the current grounding path
and supplies no before/after prompt comparison. The result applies to this
fixed-delay fixture and does not establish a live-provider latency bound.

A separate PostgreSQL 18.6 trial used the synthetic 400-chapter book and
4,001 chunks. The primary query at chapter 400 had 36 scored requests per
version per cluster. Server execution p95 fell from 5.682216 to 2.922994 s on
one cluster and from 5.577805 to 2.889291 s on the other. The candidate won all
24 paired primary blocks. The first cluster's miss p95 rose from 2.127588
to 2.135949 s. All eight chapter-400 requests
(four per version) timed out at the two-second Novel client deadline. All
eight chapter-3 requests grounded successfully, with identical prompts in
all four pairs. The server timings cover SQL execution only.
[Ranking SQL measurement #1045](https://github.com/Wisdoverse/novelworld/issues/1045).

A later PostgreSQL 18.6 trial tested skipping trigram scoring when the
lexical score was at least one. For the single-word query at chapter 400,
server execution p95 fell from 2,049.926 to 61.570 ms in one cluster and from
1,942.954 to 58.173 ms in the other. The chapter 3 control p95 rose from 24.214 to
29.361 ms in the first cluster and fell from 29.086 to 24.561 ms in the
second. The first increase exceeded both control limits of 10% and 1 ms,
so the existing query and two-second Novel client deadline stay. In the
separate Agent client trial, 12 of 16 pairs grounded on both sides with
identical prompts. All four full-question pairs at chapter 400 fell back
on both sides. The fixed-delay first-content target of 0.826 s remains below
the 1.000 s provider hold.
[Single-word ranking trial #1051](https://github.com/Wisdoverse/novelworld/issues/1051).

The [bounded score pilot #1053](https://github.com/Wisdoverse/novelworld/issues/1053)
reduced content similarity calls from 4,001 to one for the full question.
At chapter 400, seven of eight requests returned grounded context. The
unscored replay passed all eight. The original fallback stopped the trial
before scoring. Keep the #1045 SQL and two-second client deadline.

The [single-term comparison #1071](https://github.com/Wisdoverse/novelworld/issues/1071)
reduced primary-query SQL p95 by 96.18% and 96.48% across two clusters,
with all 24 paired primary blocks improving. Four controls crossed both
regression limits in the first cluster and three in the second, so the change
was rejected.

### Decision rule

A passing report keeps the current architecture. It does not justify a durable
queue, physical database split, replicas, partitioning, CDN/object storage, or
orchestration.

Likewise, a passing static architecture check prevents known source-boundary
regressions; it does not qualify database isolation, graceful drain, timeout
coverage, monitoring/alerting, replicas, or horizontal scaling. Those outcomes
need separate runtime or migration evidence.

A failure must name the failed predicate and retain the report. Open a narrow
follow-up only after reproducing it. Prefer tuning or removing work inside the
current component first. Any infrastructure proposal must state the measured
bottleneck, expected improvement, migration cost, and rollback. Do not weaken a
threshold merely to restore green CI; change the policy version when a product
requirement genuinely changes. Compare reports only on comparable recorded
hardware; a faster machine is not evidence that a slower deployment meets the
same contract.

### Branch event selection measurement

The Narrative selector considers all scoped choices before keeping the four
latest events witnessed by the requested character at the current chapter.
The events are returned in ascending chapter, choice ID, and event ordinal
order. A row limit before the witness and chapter filters would lose older
witnesses. V3 and V4 still read and validate the full choice history. V4 also
compares the durable choices with the projection and hashes the full world state.

The [#755 comparison](https://github.com/Wisdoverse/novelworld/issues/755)
at `1329d1bc` used 24 choices with two events each and a bounded dense
fixture of 1,536 choices with 16 events each. The current transition validators
accepted each record. The dense fixture measures selector work within those
bounds. Aggregate writer replay and typical history sizes require separate
evidence.

| Fixture | Median thread CPU, current / bounded prototype | Selector bytes requested from allocator, current / prototype |
| --- | ---: | ---: |
| Sparse | 2.287 / 2.048 µs | 532 / 532 bytes |
| Dense | 1,000.738 / 1,318.610 µs | 4,221,416 / 872 bytes |

The prototype retained at most four candidate events and produced the same V3 and V4
branch-only responses and Agent-visible prompt. Its dense CPU cost increased
32%, so the production selector stays in place. Wall times varied under host
contention. The timed blocks covered selection and V4 serialization, with full
response byte consumption. Choice row fetching, validation, world-state
fingerprinting, and HTTP latency were outside the timed blocks.

### Source chapter evidence measurement

Novel uses one scoped PostgreSQL SELECT for each nonempty chapter evidence set.
Empty sets skip the query. The batch has a five-second deadline and no retry.
The relationship graph checks shelf ownership, readiness, chapter count, and
saved progress after loading evidence. Its progress chapter check executes
separately.

The [source evidence comparison](https://github.com/Wisdoverse/novelworld/issues/809)
compared baseline `350ed829` with batching through the Novel Axum router. Both
arms used native release builds, the same migrated PostgreSQL 18.6 database with
pgvector, and the same warmed SQLx pool settings on one shared host. Nine
alternating pairs each scored 30 sequential reads per workload per arm.
PostgreSQL counted statements for a role dedicated to the route. Every response
matched its independent status and body oracle. The controls covered
separate novel scopes, partial and rewound progress, missing chapters, and
unauthorized requests.

| Cited chapters | Evidence SELECTs per read, baseline / batch | All statements per read, baseline / batch | Median block p50, baseline / batch | Median block p95, baseline / batch |
| --- | ---: | ---: | ---: | ---: |
| 128 | 128 / 1 | 137 / 10 | 198.8 / 28.0 ms | 490.7 / 69.5 ms |
| 16 | 16 / 1 | 25 / 10 | 40.0 / 19.4 ms | 98.6 / 51.2 ms |
| 1 | 1 / 1 | 10 / 10 | 13.3 / 14.0 ms | 34.3 / 29.9 ms |

Dense paired p50 fell by a median of 83.8%, with reductions from 69.3% to
93.7%. The dense block p50 ranged from 125.6 to 296.6 ms on the baseline and
16.5 to 63.6 ms with batching. In a separate dense profile, PostgreSQL execution
averaged 5.4 ms per baseline read while the route averaged 521.9 ms. The batch
removes 127 sequential database round trips from that response. Singleton
block p50 ranged from 8.6 to 23.4 ms on the baseline and 8.7 to 71.9 ms with
batching. The singleton latency difference is inconclusive.

These results apply to synthetic, sequential, warm-pool Novel route reads on
one contended host. Production latency and concurrent capacity require separate
evidence. Revert the batching commit to restore per-chapter evidence reads.

### Run locally

From an empty test topology:

```bash
export CACHE_MODE=redis
export REDIS_PASSWORD="Aa0._~-Z$(openssl rand -hex 16)"
export REDIS_URL="redis://:${REDIS_PASSWORD}@redis:6379"
RATE_LIMIT_RPS=500 docker compose -f docker-compose.yml -f docker-compose.e2e.yml \
  --profile redis up -d --build --wait
python3 tools/capacity/run.py \
  --policy tools/capacity/policy-v1.json \
  --report /tmp/novelworld-capacity-report.json
```

The runner uses only the Python standard library. `python3
tools/capacity/run.py --self-test` verifies policy validation and nearest-rank
calculation without starting services.

### Required CI verdict measurement

See the [#1081 retrospective](https://github.com/Wisdoverse/novelworld/issues/1081).
It records 20 matching green first attempts after #987 merged and through #1078.
It retains two matching failed first attempts separately.
Workflow creation to the last required context had a median of 937 seconds against the
702.75-second target. The smoke check was the last prerequisite in all 20 runs.
A hypothetical complete overlap of the three preflights yields a median of 848.5 seconds,
with other job completions and final gate lag fixed.
The study left CI unchanged and measured no candidate workflow.

### Image-present Compose startup measurement

Narrative, Agent, and Gateway each have a 15-second health check start period.
Their existing readiness commands, 15-second normal interval, 5-second
timeout, and three-failure threshold still apply. Compose dependencies that
require health wait for a successful readiness check. Roll back the scheduling
change by removing the three start periods from the Compose file. This
rollback changes container probe timing and requires no data migration.

The [paired startup study](https://github.com/Wisdoverse/novelworld/issues/761)
used Docker Engine 29.4.2 and Compose 5.1.3 on one hosted runner. Both arms
completed all 40 image-present starts with the same nine service-image
assignments, all 39 migrations through 0039, and four successful loopback
probes. Nearest-rank readiness p95 fell from 75.509 s to 45.505 s, a 39.74%
reduction. Each affected service reached its first healthy result about
10 s earlier. Pulling and building images were outside the timed interval.

Eight isolated Compose controls verified dependency gating, delayed
readiness, permanently failing and timing-out probes, and the transition
to unhealthy after three failures following a successful check. Never-ready
parents kept dependents unstarted in both arms. Immediate failures reached
unhealthy in about 45.1–45.2 s, and blocking probes in about 60.1–60.2 s
from container start. The paired measurements precede migration 0040.
Current-source readiness is checked separately by Production Compose Smoke.
Docker 24.0 and Compose 2.20 remain the minimum versions. The measured
speedup applies to the recorded Engine and Compose versions.

### World-turn journal SQL measurement

Migration 0040 gives both completed-journal reads an index ordered by descending
turn number within the reader and novel. They still return the selected recent
turns in ascending turn order. The character-context transaction still reads the
complete scoped choice history. Narrative serializes completed turns on the
world-state row and advances its turn number in the same transaction. The
journal SQL leaves ties unspecified if a manual write duplicates a completed
turn number within a reader and novel.

The [#750 synthetic comparison](https://github.com/Wisdoverse/novelworld/issues/750)
used PostgreSQL 18.6, the schema through 0039 at `fab2be11`, a 10,000-turn
target timeline, and two adjacent 1,000-turn reader or novel scopes. Completion
timestamps were out of turn order. Both production statements returned matching
complete rows for the four- and 100-turn limits, including pending, saved, and
skipped projection states. The table shows executed relation scan rows and
shared buffer hits for the target scope after six warm-up executions per
statement and limit. Shared buffer reads were zero.

| Limit | Baseline scan rows | With 0040 | Baseline buffer hits | With 0040 |
| --- | ---: | ---: | ---: | ---: |
| 4 turns | 10,000 | 4 | 333 | 3 |
| 100 turns | 10,000 | 100 | 333 | 6 |

Dropping only the new index restored the baseline scan and buffer counts while
preserving the returned rows. The new index occupied 720,896 bytes at 12,000
completed rows. In matched database copies, a single synthetic statement
inserting 1,000 completed turns generated 816,488 WAL bytes without the index
and 975,953 with it. This is a write-cost sample for that fixture and checkpoint
state.

In the default PostgreSQL planner mode, median Unix-socket client time for
four turns improved 26.40× for the direct read and 52.38× for the snapshot
read. No measured input met the registered 100× elapsed-time criterion.
[Issue #750](https://github.com/Wisdoverse/novelworld/issues/750) records the
raw samples and protocol.

The SQL profile measures journal access only. The capacity runner above measures
the separate 100-turn HTTP objective, including application and request work.

The single synthetic HTTP gate at `e7359b94` returned all 128 complete
100-turn reads at concurrency 16, with an independently recomputed p95
of 66.495 ms against the 750 ms objective.
[Issue #750 evidence](https://github.com/Wisdoverse/novelworld/issues/750) ·
[CI run 46738610153](https://github.com/Wisdoverse/novelworld/actions/runs/46738610153)

### Cold reader deep links

After authentication, a reader deep link loads its route module and mounts the
reader as soon as the import resolves. An isolated Chromium comparison used
the production frontend build, synthetic API responses, fresh browser contexts
and 100 scored navigations per route and build. The p95 from navigation to the
first visible authorized paragraph fell from 503.0 to 225.7 ms for an explicit
chapter and from 493.8 to 250.7 ms for a saved chapter. The explicit route
exceeded its 30% reduction target in all ten blocks.

Some requests on explicit links moved past the first visible paragraph. In a
separate 42-visit check with a one-second quiet window, each build issued the
same requests and finished with the same simulated progress. Explicit links
wrote chapter 3 once, while neutral links read chapter 2 without a write.
The two generated-chapter controls showed generated text first and at
settlement. Live Gateway authorization and database latency require a separate
service-backed measurement.
[Reader timing and settled traces](https://github.com/Wisdoverse/novelworld/issues/760)

### Canon excerpt repair CPU

A local Linux comparison timed the shipped `repair_evidence` routine against
baseline `b555a467` on one pinned AMD EPYC 7763 logical CPU. Both sides used the
same optimized Rust 1.95.0 build. Each of three runs recorded thread CPU across
11 alternating pairs per fixture. Each call received fresh inputs, and the
runner checked the excerpt bytes and confidence outside timing.

Each cell lists the three medians in run order.

| Fixture | Baseline medians (µs) | Final medians (µs) |
| --- | ---: | ---: |
| Exact excerpt | 0.455 · 0.508 · 0.451 | 0.438 · 0.453 · 0.431 |
| Punctuation-normalized full match | 4.612 · 5.245 · 4.951 | 4.650 · 5.133 · 5.073 |
| Ordinary partial match | 37.416 · 42.368 · 37.553 | 8.070 · 8.894 · 7.708 |
| Invented excerpt | 23.415 · 23.266 · 23.517 | 14.548 · 14.786 · 14.863 |
| Synthetic repetitive partial stress | 68,863.556 · 65,388.135 · 76,237.576 | 25.205 · 25.490 · 27.062 |

Two independent comparisons of the first implementation exceeded the 1.10×
exact-control ceiling at 1.113× each. The final implementation compiles the
partial matcher separately so its register and stack use stays out of the
wrapper that handles exact matches. All three final controls met the 1.10×
ceiling in every run.

The ordinary fixture changes a quote from Chapter 3 of the H1
`en-utf8` corpus case. The ordinary partial match improved 4.64× to 4.87×.
Only the repetitive stress fixture exceeded 100×. Production import latency,
provider quality, and readiness objectives require separate evidence.
[Protocol and raw samples](https://github.com/Wisdoverse/novelworld/issues/795)

### Early character source match CPU

Keep the source matcher at baseline `e4566869`. All four prefix trials failed
the control criteria. Each comparison used eight paired release blocks and
alternated the order of baseline and trial. In the specialized trial, median
thread CPU for the full early lookup fell from 47.35 to 3.21 µs at 442,375
bytes and from 637.87 to 3.58 µs at 4,536,007 bytes. The larger result was
178× by the ratio of medians and 205× by the median of paired speedups.
Median paired CPU time rose 15% for ordinary English misses, 11% for ordinary
mixed text, and 12% for late Chinese matches. These full lookups were slower
in five, six, and six of eight pairs, respectively. The runs measure synthetic
lookup CPU. Scheduling contention limits elapsed-time conclusions.
[Protocol, ranges, and reproduction archive](https://github.com/Wisdoverse/novelworld/issues/823)

### Character list route measurement

The single registered comparison used 12 alternating pairs on the Novel
Axum router for `GET /novels/{id}/characters?chapter_chat=true` with local
PostgreSQL 18.6. The sequential primary fixture had 50 names near the start
of a 256 KiB chapter at progress 2 of 3. Pooled request p95 was 213.836218 ms
on the baseline and 208.157384 ms with a request-local ASCII fold. The fold
missed the 30% reduction target and won 4 of 12 pairs.

Three controls exceeded the 5% pooled regression limit and had median
paired p95 ratios above one in both orders. Pooled p95 rose 33.1% for the
11,026-byte chapter at concurrency eight, 9.6% for the single-name lookup
at concurrency one, and 59.5% for the completed reader at concurrency
eight. CPU pressure (some avg10) ranged from 80.62% to 97.58% at cell edges.
Shared-host scheduling limits attribution of the latency differences.
The fold was rejected.
[Registration, results, and reproduction instructions](https://github.com/Wisdoverse/novelworld/issues/1082).

### Scanned character profile merge CPU

Import merges character profiles in source order before it ranks and retains
up to 50 profiles. The resolver uses linear lookup through 50 candidates.
If the cast grows beyond 50, it builds a temporary index for the rest of the
profile merge. Exact canonical names take precedence. An alias link must
identify exactly one distinct owner across both lookup directions.

Relationship endpoints resolve after the cap. A shared alias can become unique
when its other owners fall outside the retained cast. The index adds transient
memory for normalized names and aliases. Ranking still sorts the full cast.
A profile still keeps its lexical spellings in source order for source checks.

Nine alternating pairs of optimized complete merge calls used matching inputs
and produced matching serialized output hashes. For 9,600 distinct profiles
with one alias each, median thread CPU fell from 3,491.814 to 29.637 ms.
The median paired speedup was 127.161×, with a range of 95.573× to 146.344×.
Allocation requests increased from 144,017 to 163,243 per call. Cumulative
requested bytes increased from 21,585,335 to 24,163,887 per call.

| Fixture | Median paired CPU speedup |
| --- | ---: |
| 9,600 distinct profiles without aliases | 29.380× |
| 320 distinct profiles with aliases | 6.401× |
| Ordinary cast, 64 mentions and 22 retained profiles | 1.038× |
| Repeated cast, 288 mentions and 12 retained profiles | 0.914× |
| Repeated cast, 6,400 mentions and 32 retained profiles | 1.013× |

The 12-profile repeat took 9.37% more CPU in the median paired comparison.
The results support the large-cast optimization and measure CPU for one merge
call. Import elapsed time, readiness, and provider quality require separate
evidence. Revert the resolver, its differential tests, and this section together.
[Comparison protocol](https://github.com/Wisdoverse/novelworld/issues/844)

## Deferred to H5

The `novelworld_durable_commit_acknowledgements_total` counter records
successful owner-database COMMIT acknowledgements with the fixed operation
labels `import`, `chat`, and `world_turn`. Completed replay, fenced or stale
work, invalid input, failed statements, and rolled-back transactions do not
increment it. A world turn counts when its durable state and journal commit is
acknowledged even if the separate memory projection is still pending. Process
restarts reset the counter, and a crash or lost acknowledgement between database
commit and metric emission can omit a sample; these counts are not authoritative
lifetime facts or whole-journey success. Existing global labels, metric
contracts, and frozen evidence remain unchanged.

PR #569 delivers optional Alertmanager routing and duplicate suppression.
Real-recipient delivery and on-call paging remain unverified. Deployment-wide journey
denominators and latency, the initial SLO/error budget, postmortem tooling,
and H5 Observation remain pending.

### Import readiness measurement boundary

This pre-instrumentation contract defines one logical import, before an SLI,
SLO or observation window is implemented. The operator decision is whether
accepted imports become durably ready within a separately registered cutoff,
and whether a miss needs queue/lease, provider, extraction or persistence
investigation. Structural readiness does not establish extraction quality.

| Boundary | Definition |
|---|---|
| Opportunity | One new runtime-created, committed `novel_import_jobs` row, identified privately by `novel_id`; a batch contributes one opportunity per job. Existing ready-catalog attachment, rejected admission and rolled-back creation add no new import opportunity. An ambiguous HTTP result does not remove a job that committed. |
| Cohort and denominator | Register source scope, enrollment window, release/provider profile, cutoff `T`, sampling uncertainty and privacy rules before observation. Enroll every eligible committed job and preserve the original aggregate cohort size; do not count only surviving, successful or recently active rows. Final evaluation occurs after every registered cutoff. Before then, report open work without shrinking the cohort. |
| Clock and retries | Use the enrolled job's immutable `created_at` as the declared database clock origin. Its `now()` default is transaction time, not an HTTP receipt or COMMIT acknowledgement. Queue time, every attempt, reclaim and explicit retry remain in the same opportunity and clock; `attempt` increments do not add opportunities. |
| Good | A valid owner-state observation at or before the registered cutoff proves the job `completed` and its canonical novel `ready`, published by the existing completion transaction after its authoritative-data guards. A provider response, 202 or process counter alone is insufficient. |
| Bad | Evidence rules out prior on-time readiness. A not-ready cutoff snapshot suffices only under a proven, registered monotone-readiness history without downgrade, restore or repair gaps. Pending, active and retryable failed work remain in the cohort; a failure before the cutoff may still recover. Automatic attempt-budget exhaustion belongs to the same opportunity. |
| Unknown | Missing or unreadable state, interrupted observation, and unproved downgrade, restore, repair or history gaps stay unknown when prior on-time readiness cannot be established or ruled out. Seeing ready only after the cutoff does not prove on-time or late completion. An unavailable or removed row cannot silently leave the denominator; shelf detach/account deletion preserve canonical imports under current ownership rules. |
| Latency | A private observed readiness time minus the enrolled clock origin is an upper bound including queue/retry and sampling delay. Report that uncertainty. `updated_at` changes during claims, renewal and progress and is written before completion COMMIT; the schema has no dedicated first-ready or COMMIT-ack timestamp. It cannot establish exact readiness latency. |
| Report and decision | At final evaluation, reconcile the original cohort as good + bad + unknown and report coverage separately. An incomplete cohort or unresolved unknown cannot establish an SLO pass. Diagnose known misses with owner states and existing correlation; do not publish job/user identifiers, content or source keys as metric labels. |

Apply final classes in order: retain valid on-time good proof; otherwise bad
requires proof ruling out on-time readiness; otherwise the outcome is unknown.
Later regression, deletion or an interrupted sample does not erase a proven
on-time readiness event.

The existing process-local commit-acknowledgement counter cannot reconstruct
this cohort across restarts, lost acknowledgements or unknown outcomes. The
120-second import objective above belongs to its deterministic capacity
workload; it is not a live-provider SLO. A live cutoff, target, sampling policy
and observation window need separate reviewed registration. Deployment-wide
journey SLIs/SLOs, readiness alerts and H5 Observation remain pending.

### Observe a selected import cohort

Use [`import_readiness.py`](../infra/ops/import_readiness.py) on Linux to capture
one read-only observation of a registered cohort. It requires Python 3, Docker
access, and `psql` inside the PostgreSQL container. The database role must read
`novel_import_jobs` and `novels`, and call `pg_control_system()`.
The tool makes no provider request and changes no application data.

To verify the observer with a disposable PostgreSQL container, run the native tests.

```bash
PYTHONDONTWRITEBYTECODE=1 python3 tests/e2e/import_readiness_test.py --native
```

The fixture waits for the final PostgreSQL server on container loopback before
it initializes the schema.

Register the complete selected cohort after its jobs commit and before their
cutoffs. Use unique novel IDs and the exact job `created_at` values.
Read timestamps as JSON to retain a supported timezone representation:

```sql
SELECT novel_id, to_json(created_at) AS created_at
FROM novel_import_jobs
WHERE novel_id IN ('<novel UUID>'::uuid);
```

Read the database system identifier with `SELECT system_identifier::text FROM
pg_control_system();`. These values are private observation inputs.
The selected cohort does not represent every deployment import or a random
sample. The source SHA and profile are operator declarations, not verified
runtime provenance.

Save a private registration file with this shape. Replace the placeholders and
choose a reviewed cutoff; `120` below is an example, not a live SLO.

```json
{
  "version": 1,
  "source_sha": "<40-character lowercase commit SHA>",
  "profile": "single-node-v1",
  "database": {"system_identifier": "<decimal identifier>", "name": "novel_world"},
  "cutoff_seconds": 120,
  "jobs": [{"novel_id": "<UUID>", "created_at": "<timestamp with timezone>"}]
}
```

Use the configured PostgreSQL container and database role in this command.

```bash
chmod 600 /private/import-cohort.json
python3 infra/ops/import_readiness.py \
  --registration /private/import-cohort.json \
  --evidence /private/import-observation.json \
  --container novel-postgres --db-user novel
```

Run the same command for later observations. The first observation must find
every registered job and novel, verify their origins, and precede every cutoff.
Incomplete or late enrollment fails without reducing the cohort. The evidence binds the original
registration. Changing that registration requires a separate prospective cohort.

The output contains aggregate counts, coverage, and sampled latency upper
bounds. A completed job with a ready novel, observed on time, establishes Good.
Later regression, deletion, or collection failure does not erase that proof.
Unresolved jobs are Open before cutoff and Unknown afterward. This observer
cannot rule out prior readiness, so Bad remains zero. It produces no SLO verdict
or error-budget decision. A late ready sample does not prove on-time completion.

Keep the registration, evidence, and lock file private. Evidence uses mode 0600
and atomic replacement; an exclusive lock rejects a second writer.
Collection errors return nonzero with a sanitized code and preserve prior
evidence. They do not return old counts as a fresh observation. Do not delete
evidence or change timestamps to hide missing coverage.

### Uploads while parsing is busy

Parsing capacity is independent of upload acceptance. New accepted books remain
`pending` in `novel_import_jobs` with attempt zero until the existing worker can
claim them. `429 upload_capacity_busy` means short-lived upload preparation is
busy; `503 import_capacity_busy` remains a bounded retry admission response.
A 202 confirms durable acceptance, not completion or model quality. The UI can
select 50 books and submits bounded batches sequentially; partial acceptance
preserves confirmed books. After an unknown batch response, check the shelf
before resubmitting those files. PostgreSQL owns the queue; Redis is optional
projection/cache infrastructure. Original files are retained only when the
S3-compatible storage configuration is enabled.

### Optional RustFS storage and Redis projection

[Deployment configuration](../DEPLOY.md#显式启用-rustfs-原文件存储) covers the
operator-managed RustFS endpoint, application credentials, prefix permissions,
and the separate object-storage backup boundary. RustFS is not provisioned by
the repository Compose stack. Novel Service `/ready` includes `HeadBucket`
when S3 is enabled; the health script does not independently manage or qualify
an external RustFS deployment. Check both the operator's storage health and an
application-account PUT/GET/DELETE probe, including denied out-of-scope access.
An unreachable endpoint, missing bucket, or denied HEAD must be resolved before
accepting retained-source uploads; never treat lost source bytes as recoverable
from Redis.

With `CACHE_MODE=redis`, confirm authenticated Redis readiness and Agent Service
readiness after recreation. Redis holds disposable message projections, while
PostgreSQL owns imports, leases, and committed turns. Enabling either optional
dependency does not backfill old source files, rerun terminal imports, implement
automatic content deduplication, or qualify model quality. Ready shared-catalog
attachment is the current reuse path; replacing a failed shelf entry must
preserve terminal import history and use a separately authorized successful
import/attachment followed by supported shelf removal.

The Agent Service PostgreSQL readiness probe uses one statement with a
two-second deadline in either cache mode. The chat and summary reads allow
empty tables. Readiness also requires exact matches for the revision and
persona columns, validated check constraints, and unique indexes. After an
upgrade or restore, compare schema mismatches with the shipped migrations.

### Advanced D20 entry reports unavailable

The [Novel client test](../services/narrative-service/src/infrastructure/http/novel_client.rs)
checks status, code, and retry hints over loopback HTTP. The
[Narrative response test](../services/narrative-service/src/interface/http/mod.rs)
checks exact public responses. Live service, provider, browser, and upgrade
behavior requires separate evidence.

Inspect the typed response before treating this as a service outage.
`422 game_rules_unavailable_at_progress` for v1 means the immutable template
references chapters the reader has not unlocked. V2 citations are provenance,
not an unlock decision. Continue reading or choose narrative mode for the v1
progress response; do not regenerate the template, advance stored progress, or
retry provider work to bypass that boundary. `422 game_rule_sources_unavailable`
means no usable source-backed mechanic was found or bounded input exceeded
32 KiB. That preflight failure takes no generation claim and dispatches no
provider request; more reading does not automatically fix missing mechanics or
the input bound. Choose narrative mode or wait for corrected canonical source.
For v2, claim admission uses one five-second PostgreSQL transaction attempt;
never retry an uncertain commit or dispatch provider work after unknown outcome.
An ambiguous durable claim may remain and is not budget-refilled. Before applying
0030, the release target must contain all eight required barriers (0021/0024/0025/0030/0036/0037/0038/0039);
old Novel and Narrative writers must both be stopped and drained, then restarted
as compatible versions. Template generation failure and dependency failures are
separate cases. Migration 0031 adds series tables through the normal managed
migration path and does not add a release barrier. Migration 0033 permits a
background-only series with a pending D20 snapshot; it also follows the normal
managed migration path. `409 series_rule_source_unavailable` for a pending
target member means the selected source book has not yet supplied a ready v2
template. Migration 0035 adds default-off series contribution consent. Apply it
before using the matching Novel/frontend version; desktop embeds it. Community
suggestions read live membership pairs without model dispatch, and withdrawal
or account deletion removes contributions from subsequent reads. A suggestion
is a grouping hint, not a verified common setting. No operator key or new
environment variable is needed; see [ADR 0012](./adr/0012-opt-in-community-series.md).
Migration 0034 allows the reader to associate books before confirming
a shared background; `409 series_background_pending` means shared D20 is not
available until that one-time confirmation. Narrative mode remains available.
The reader may explicitly generate
rules for the source book in series management; do not generate target-book
substitutes, reset a terminal generation claim, or treat the 409 as an outage.
Upgrade Novel, Narrative,
and frontend together; after series-bound state exists, rollback to an
application that cannot read it is unsupported. The [D20 responsibility and
evaluation plan](./adr/0009-bounded-laya-d20-adjudication.md) explains the optional Laya (Jev) classification preview and its fallback. A
missing or failing classifier is not this 422 and falls back to the template
check for a new advanced turn; frozen decisions replay without another call.
Both names refer to the same decision capability; configuration still uses
`LAYA_API_URL` and `LAYA_API_KEY`, set together for a private endpoint reachable
from both Novel and Narrative containers. Prefer reusing an existing configured
private/shared Laya service; normal source and Jenkins startup do not provision
one. A standalone instance requires explicitly applying `docker-compose.laya.yml`
and starting it with `--profile laya` as documented in `DEPLOY.md`. If either
setting is unset, new classifier calls stop and template fallback applies to new
advanced turns; frozen decisions are unchanged. No semantic-quality qualification
is implied.

An original player may enter with no initial place. Deploy Narrative, Agent,
and frontend together while ingress is quiesced. Once a `null` player location
is stored, an older runtime that requires a place cannot safely read it;
recovery requires a compatible forward release.

### Migration 0002 rejects a legacy progress row

Migration 0002 replay must preserve import-created progress metadata for
`pending`, `parsing`, or `error` novels that have no effective chapter within
their advertised `total_chapters`; `current_chapter = 1` does not prove a
chapter exists. It must still fail closed when a `ready` or missing/unrecognized
status has no effective chapter. Only normalize against an existing effective
chapter. Before a managed release replays migrations, take and verify a
PostgreSQL backup. Do not delete or rewrite progress rows to make migration 0002
pass. If the error persists, collect only aggregate counts grouped by novel
status, advertised chapter count, actual chapter shape, and progress validity;
keep book, reader, and chapter content out of logs and review artifacts.

The one-click `start.sh` builds images before `docker compose down`, so a build
failure leaves existing containers running. After a successful build it stops
old writers, then starts the full stack with `up --no-build`, including migration
replay. It is not an ingress-only recovery command.
For an existing stopped edge container, follow the single-container Nginx
restart procedure in [DEPLOY.md](../DEPLOY.md); do not start dependent services
as a side effect.

Migration 0019 detects first adoption by checking whether `user_novels` exists
before creating it. It captures that decision in a transaction-local setting
while holding the `novels` lock. A missing relation permits the initial
uploader-shelf backfill; an existing relation, even an empty one, is preserved
as the adopted state so replay cannot resurrect an intentional detach. This is
not a general repair for an arbitrary partial historical migration. The
`full_migration_replay_preserves_incomplete_progress_and_terminal_imports` integration regression
covers repeated full migration replay and detached-shelf preservation. Issue
#424 tracks the final CI and live deployment evidence.

### Migration 0038 rejects a completed world turn

Migration 0038 aborts, unchanged, when a completed `world_turns` row has a
`NULL` or non-object `transition` or `result`. The error is `cannot tighten
world turn completion: a completed world turn lacks an object transition or
result`. The transaction rolls back, so rows and the old check stay in place,
and the services that wait on migration stay stopped. A restore from an older
artifact can stop at the same migration step with the restored data loaded.
Take and verify a PostgreSQL backup first. Do not delete those rows, fabricate
a transition or result, change their status, or weaken the check to make 0038
pass. Collect only aggregate counts by missing column and memory projection
status; keep player actions, world state, and generated text out of logs and
review artifacts. Apply only a reviewed repair with explicit authority, then
rerun the managed migration. See [DEPLOY.md](../DEPLOY.md#world-turn-completion-check-migration-0038).

### Migration 0012 or 0039 rejects a choice or template

Migration 0039 aborts, unchanged, when a `user_choices` transition lacks a
required key or a value of the required JSON type, when its rendered narrative
is missing or differs from the consequence, or when a `ready`
`novel_game_rule_templates` row has `NULL` or non-object content. The error is
`cannot tighten choice transition checks: an existing choice violates required
values` or `cannot tighten game rule template state: an existing template
violates the state contract`. A replayed 0012 runs the same choice check first
and fails with the same choice error. The transaction rolls back, so rows and
the old checks stay in place, and the services that wait on migration stay
stopped. A restore from an older artifact can stop at the same migration step
with the restored data loaded. Take and verify a PostgreSQL backup first. Do not
delete those choices or templates, fabricate transition values or content, reset
a template's status or attempt, disable ready-template immutability, or weaken a
check to make the migration pass. Collect only aggregate counts by missing key
and template status; keep choice text, consequences, transitions, and template
content out of logs and review artifacts. Apply only a reviewed repair with
explicit authority, then rerun the managed migration. See
[DEPLOY.md](../DEPLOY.md#required-choice-and-template-values-migration-0039).

### Series recognition abstains

A low-confidence Laya result is a valid abstention, not an association failure.
Check the configured endpoint/version and the owned Ready candidate set.
Book titles may be arbitrary and authors absent; neither is a required match
key. Novel can rank candidates using internally stored, source-cited whole-book
location/faction names. Only a unique strong local candidate after a normal
Laya abstention is shown, labeled as a server heuristic and still requiring
reader confirmation. Tied, incomplete-Canon or oversized Ready shelves
abstain; use manual selection rather than retrying paid work. Recognition sends only the reviewed
metadata and bounded chapter-1 location/faction names; it does not send
raw excerpts, summaries or later plot. The optional pinned private endpoint
rejects state overflow instead of silently truncating it. A runtime upgrade
alone does not qualify matching accuracy.

Novel reads the latest Canon models for the target and at most 128 authorized
Ready shelf candidates in one PostgreSQL statement. The Canon read has a
five-second deadline and no retries. A missing model contributes no evidence.
An unreadable latest model fails the request before dispatch. Oversized
shelves abstain before the Canon read.

The dialog offers manual association and an explicit DeepSeek second opinion.
Ordinary recognition never triggers a paid fallback. The second opinion requires
an actual DeepSeek configuration and no Diagnostic binding, has a 30 s total
deadline and one physical attempt, with at most 512 total output tokens including
reasoning when enabled, and caches only a validated candidate or
fixed reason. Pending/unknown claims are not reclaimed after restart; do not
delete them to force a retry. Result-only queries (`check_only=true`) never
create a claim or dispatch, even when inputs have changed. Laya endpoint changes
change cache identity; for an in-place model upgrade, use a new endpoint identity
to avoid retaining prior-version suggestions. Repeated requests reuse state while rechecking
current shelf permissions and Ready sources. Apply 0032 before starting the new
Novel service. Shelf/account deletion and safe export include this owner state.
See [ADR 0011](./adr/0011-confirmed-series-worlds.md) and
[arbitrary-title matching #440](https://github.com/Wisdoverse/novelworld/issues/440) for
source, test, CI, deployment and semantic-quality evidence limits.

### Existing world cannot reach later source scenes

Inspect the effective source chapter separately from the immutable entry
checkpoint and current turn number. After the current turn reaches terminal memory projection and no
scheduled/delayed event remains, the reader automatically admits one next source
chapter. Its turn source must match the current effective source, so reloads
cannot advance the same turn twice. Admission is provider-free; subsequent
ordinary actions consume newly eligible events. Inspect user/novel identity,
progress/route agreement and pending recovery if automatic admission is absent. An empty safe
Canon delta is not proof of newly plotted events.

`reading_progress_changed` means the exact progress snapshot or self identity
changed before the guarded owner update. No progress write or source dispatch
occurred from that attempt. Recover the latest state; restore a rewound original
reading boundary only through the deliberate original-reading recovery. Update
Novel before the automatic frontend: older Novel versions refuse the new guard
field without admitting source.

`world_source_busy` means a turn or its pending memory projection retains
authority; finish exact turn recovery first. `world_source_changed` requires a
fresh world view and a new deliberate action after resolving the old operation.
`world_source_order_conflict` means new pinned extraction order would precede an
already advanced event; do not reorder committed history.
`world_source_unavailable` requires the exact pinned chapter/model or bounded
safe definitions; do not substitute latest Canon or crop provenance.
`world_source_outcome_unknown` retains the original key and command until
progress is restored and exact replay returns current guarded truth. A Novel
advance followed by Narrative failure is a partial two-owner outcome; never
rewind progress or reset the world to hide it.

Apply 0036 before enabling matching Novel/Narrative/frontend source admission.
The managed release drain/marker sequence remains mandatory. Older Narrative
cannot read extended schema-v2 worlds; recover by forward deployment. Source
journal rows are included in export and cascade with their owning world.

## Pull request CI verdict time

The [CI retrospective](https://github.com/Wisdoverse/novelworld/issues/761)
examined 150 completed pull request attempts at the registered cutoff.
Three successful runs matched both the effective source and the selected job
signature. Their elapsed times from workflow creation to the last required
verdict were 6,196 s, 6,996 s, and 8,910 s. The median was 6,996 s.

The median run's last-finisher chain spent 1,813 s waiting for the first job
to start, 517 s executing jobs, and 4,666 s waiting after dependencies. The
waiting intervals include runner queuing and GitHub scheduling. The study
fell short of the 20 comparable green runs it sought and provides no evidence
of a 25% reduction in CI verdict time. The issue retains the source matches,
outcomes, and reproduction scripts.
