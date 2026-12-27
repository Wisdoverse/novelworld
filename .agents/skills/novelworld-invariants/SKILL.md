---
name: novelworld-invariants
description: Check NovelWorld import leases, world turns and projection recovery, summary dispatch, or erasure restore when their durable protocol changes.
---

# NovelWorld invariants

Run `bash tools/lean/check.sh` with the Lean version in
`tools/lean/lean-toolchain`. Read [the coverage guide](../../../tools/lean/README.md)
for source owners, transition assumptions, and the implementation tests.

The durable protocol family's source sync revision is
`bae8237b9ea3efa5495a095880d3beb74ee6f50a`. For another proof family, use its
neighboring guide in `tools/lean` and that guide's source sync revision.
Compare the relevant owners to the applicable revision before interpreting
a proof pass.
Read changed guards and transactions in source order. Check that the proof
still represents each atomic write and what can happen between writes.

For a relevant change, run the focused implementation test against the intended
source. Weaken the corresponding guard in an isolated proof copy. Confirm the
failed assertion or executable trace before you discard the copy. If the
implementation breaks the invariant, report the concrete history. If the model
misses a valid source transition, correct the model and rerun the checks.
Move the sync revision only after you recheck this correspondence.

Use the Lean checks with the existing bounded TLC models and integration tests.
Keep the scope and assumptions with every result. For source drift, use pstack
`/maintain-formal-verification-skill`.
