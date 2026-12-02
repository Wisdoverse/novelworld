# Issue #760 cold reader fixture

## Production UI and fixture

Build the exact frontend at revision
9ef74fbabfab7221cec908ac2655cb87fc6ec99e using the frozen frontend lockfile.

    cd frontend
    pnpm install --frozen-lockfile
    VITE_API_URL=/api pnpm build --manifest

The manifest option adds Vite's output-module map. The registered build used
Vite 8.3.8, React 19.3.1, and Playwright 1.65.1. Chromium 156.0.8078.4 was
a pinned executable; this does not depend on obtaining the Playwright
distribution's default browser. Use that Chromium binary in the commands
below.

    export NW_CHROMIUM=/path/to/chromium
    export NW_FRONTEND=$PWD
    NW_OUTPUT=/path/to/new/output node /path/to/measure.cjs smoke
    NW_OUTPUT=/path/to/new/output node /path/to/measure.cjs registered
    python3 /path/to/summarize.py /path/to/new/output/registered.jsonl

The script serves the production output over unthrottled loopback HTTP with
gzip level 6 for HTML, JavaScript and CSS. It imports the existing synthetic
browser fixture table and adapts that table to ordinary HTTP responses.
The setup, authorization, novel, saved/current progress and chapter canaries
are served by the scoped fixture routes. Font downloads are blocked. The
fixture server is warm across samples and all narrative content is synthetic.

The two excluded warm-ups per route and the 100 scored runs per route each
use a fresh browser context with service workers blocked, empty storage
other than the synthetic session tokens, and the HTTP cache disabled.
Contexts run serially in one browser, with a 1280×800 DPR1 viewport. Ten
blocks contain ten explicit and ten neutral navigations. Alternate blocks
reverse route order. The explicit route requests novel-1 chapter 3. The
neutral route resolves the saved novel-1 chapter 2. Both verify the
fixture authorization response's user identity before accepting the record.

The primary endpoint is the first paragraph in the viewport of the correctly
scoped reader, observed after two animation-frame callbacks with a computed
visibility and bounding-box check. The DOM observer records the earlier
matching text appearance. Chromium's Element Timing observer did not report
the dynamically marked paragraph during preflight. The primary metric is
the conservative visibility observation, with no compositor timestamp claim.

The resource timing evidence includes setup and completed authentication,
the lazy reader module and its manifest-reachable exclusive static assets,
and the actual canonical/effective chapter requests. The optimistic
bytes-only model moves that asset transfer earlier by at most the smaller
of the observed setup-through-auth span and the reader-exclusive asset span.
A separate deliberately generous model erases the entire auth-completion
to first reader-data request interval. Both reuse all other observed timing.
Nearest-rank p95 is computed after subtracting the counterfactual amount
from each run. These bounds describe the chosen fixture and host.

The first exploratory observer attempt used Element Timing, which did not
produce a paragraph entry for this text. A later attempted scored run using
Playwright request interception also hit fixture teardown and transport
failures. It was stopped and retained. The final registered run uses the
same synthetic stub response table over local HTTP. The production source,
authorized route/canaries, locked build, browser profile, sample counts, gzip,
and threshold stay the same.

The local HTTP attempt reached two scored authorized explicit paragraphs
before instrumentation was stopped to preserve successful-vs-canceled preload
attribution. Browser shutdown also generated closed-context errors for
unstarted schedule slots. Those rows are separate from the isolated cohort
and do not count as visits. The opt-in workflow runs a fresh homogeneous
cohort and keeps incomplete records and canceled network transfers visible.
It is triggered by deliberately pushing only the temporary
`measure/reader-first-paragraph-760` ref. Default workflows remain as configured.

This is synthetic browser evidence, without real Gateway authorization,
service-backed reader state, production network, or provider traffic.

The hosted artifact includes `browser-manifest.json` with the downloaded Google Chrome for Testing archive SHA-256 and the binary's reported version. Keep hosted observations separate from local Playwright Chromium observations, even when the version strings match.

Run `measure.cjs controls` against the same bundle to verify anonymous access,
definitive rejection of an invalid token pair, retention of an invalid access
token with no refresh token, and rejection of a wrong-book paragraph by the
measurement harness. The wrong-book fixture keeps canonical metadata valid
so the reader can display the canary that the harness must reject. Anonymous
and definitively rejected sessions wait for the real login form. Its public static
imports may overlap the reader's, so the controls forbid the reader entry and
every reader asset absent from the boot and login closures. The registered
timings still use the original boot-relative asset group.

## Authorized reader mount comparison

The temporary workflow builds the registered baseline and exact candidate
frontend in separate detached worktrees. It applies `instrument.cjs` to both
before build. The matching marks record reader import invocation, promise
fulfillment and the reader's first layout effect. The measurement harness
records the first reader data request and paragraph with the same fixture.
Instrumented files exist only in the comparison worktrees.

Set `NW_FRONTEND` and `NW_CANDIDATE_FRONTEND` to the two built frontend
directories, plus the same `NW_CHROMIUM` and a fresh `NW_OUTPUT`, then run
`measure.cjs registered` and `summarize.py` as above. Both arms share one
browser process and HTTP server. Each route per arm has two excluded warm-ups
and 100 scored navigations. Arms alternate first position in each balanced
block. The summary keeps the measured phases, API request signatures,
per-block and pooled p95 comparisons. `measure.cjs controls` checks both
arms and adds the unrelated public home route. The workflow also runs the
existing browser fences and native app route tests for both builds.

## Unscored settled follow-up

The same two marked production builds run `measure.cjs settled` for ten
fresh contexts per arm and ordinary route, plus one distinct generated
chapter control per arm. `settled-smoke` uses one context per cell locally.
The hosted follow-up runs these controls only and preserves the earlier
registered timing evidence.

The observation closes after at least 1,000 ms since first visible text
and the last observed fixture API activity, with no pending requests and
the required canonical and effective chapter reads complete. It times out
10 seconds after the first visible paragraph. Explicit links require
one progress PUT for chapter 3 and a subsequent browser GET confirming
it. Neutral links require a read of chapter 2 with no mutation. The fixture
advances its seeded timestamp by one second per progress PUT. Its independent
server snapshot and the browser readback must agree. These checks cover
modeled fixture progress and timestamp, without a database or Gateway.

The trace retains each owned request, including repeats, failures, statuses,
known synthetic query parameters and validated mutation bodies. The generated
control compares distinct canonical and generated canaries and records which
paragraph was visible first as well as which eventually settled. The original
timings use the canonical fixture. Run `summarize-settled.py settled.jsonl`
to compare complete request signatures and occurrence counts. The finite
quiet interval places a bound on the traffic claim.
