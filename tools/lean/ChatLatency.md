# Grounded chat nearest-rank bound

[ChatLatency.lean](./ChatLatency.lean) checks a lower bound for the
[synthetic grounded chat study in #763](https://github.com/Wisdoverse/novelworld/issues/763#completed-prospective-measurement).
The study ran at `eead301e0f9e4c78c3c2e1b1566bb9a851206139`.
Its [eligibility and pooling functions](https://github.com/Wisdoverse/novelworld/blob/eead301e0f9e4c78c3c2e1b1566bb9a851206139/tools/capacity/grounded_chat_study.py#L40-L79)
require eight successful fresh streams and one excluded overload per group.
The [stream meter](https://github.com/Wisdoverse/novelworld/blob/eead301e0f9e4c78c3c2e1b1566bb9a851206139/tools/capacity/run.py#L384-L409)
records first nonempty content and the matching committed acknowledgement.
The study [registers a 1,000 ms hold](https://github.com/Wisdoverse/novelworld/blob/eead301e0f9e4c78c3c2e1b1566bb9a851206139/tools/capacity/grounded_chat_study.py#L14-L16).
The [stub sleeps before emitting content](https://github.com/Wisdoverse/novelworld/blob/eead301e0f9e4c78c3c2e1b1566bb9a851206139/tests/e2e/mock_openai.py#L143-L163).
The meter, workload policy, and stub are byte-identical at
`974fe5914a2478a370a7d912cf42926cbf60941c`. The prospective study
driver is preserved at the measured revision.

## Rank and evidence

For a sorted nonempty sample list of length (n), a valid one-based
rank (r) is at or above the hold exactly when at most (r-1)
samples are below the hold. Equivalently, at least (n-r+1) samples
must be at or above the hold. Ties at the hold count on the held side.
The proof uses zero-based indexes internally. It specializes to rank
190 of 200 and a minimum of eleven held samples. A sorted list of
190 zeroes and ten one-second samples has only ten held samples and a
zero at rank 190.

Decode the hosted comparison block in #763 into
`issue-763-hosted-comparison.tar.xz`. Verify its SHA-256 digest
`a4cebdf040c775a753f8fea1d701c5926eb55611ec79b77982d990972e9f26d3`.
Inspect the three archived files and run the standalone `verify.py` offline
from the extraction directory. The warm-up is excluded. The 25 scored
groups each have eight eligible streams and one excluded overload.
Read the archived observation decimals as integers in units of 10⁻¹⁶ seconds
and sort the 200 values. The selected value is `11009956419998161`
with 189 values below it, one equal value, and ten above it.
All 200 scored values are at least one second.

The pinned [Python selector](https://github.com/Wisdoverse/novelworld/blob/eead301e0f9e4c78c3c2e1b1566bb9a851206139/tools/capacity/run.py#L156-L162)
uses floating-point multiplication and a ceiling. It selects the same
190th observation for 200 values. The Lean arithmetic uses exact integers.
It proves that a candidate with this one-second lower bound exceeds
both the archived p95 divided by 100 and three quarters of that p95.

Replacing a fresh sample with missing content or a replay rejects its
group. The registered comparison then lacks one complete scored group.
A positive sub-hold observation is eligible but disables the archived
study's observed-hold interpretation. The theorem only applies when
enough included observations retain an effective hold and their first
content comes from that fresh provider call. It does not characterize
production or a different provider profile.

## Checks

Use the [pinned Lean toolchain](./lean-toolchain) from the repository root.

```bash
lean -j1 -DwarningAsError=true tools/lean/ChatLatency.lean
```

In a scratch copy, reduce the minimum held count in `study_floor` from
eleven to ten. The proof fails, and `ten_holds_counterexample` witnesses
why the weakened statement is false.
