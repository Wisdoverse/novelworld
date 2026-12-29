# SSE delimiter search

The baseline source revision is `882fd6f919faada7a73c6e60983a53413febd049`.
The suffix scan corresponds to decoder blob `f0b49e800b85a05c5ba6de1d84a221ced5e4cc43`.
Run
`bash tools/lean/check.sh` from the repository root with the pinned
[Lean 4.37.1 toolchain](./lean-toolchain) on `PATH`. To audit dependencies,
run `#print axioms` on each named theorem in a scratch copy.

[SseScan.lean](./SseScan.lean) models the delimiter search in
[`SseDecoder`](../../crates/llm-client/src/providers/sse.rs). The model
classifies bytes as CR, LF, or other. When a push succeeds, the remaining
buffer has no delimiter except a possible final CR. The next push can skip
the entire known prefix. It backs up one byte when the buffer ends in CR.
That byte can begin a CRLF delimiter when the next piece starts with LF.
At end of input a final CR counts as a one-byte delimiter.

The proof uses the first delimiter in the full buffer as the reference. The
resumed search returns the same byte index and the same line cut after any
append to a successfully drained buffer. A scan that finds no complete line
leaves a buffer with the same drain condition, including after a resumed
search. Consuming a delimiter removes at
least the bytes examined in that search. The Rust decoder then resets its
search start to zero in the remaining suffix. `finish` also starts at zero.

For repeated pushes with no consumed delimiter, the search bound is the
total appended bytes plus the number of pieces. Delimiter-free pieces visit
only new bytes. After a delimiter is consumed, a reset starts at the first
unconsumed byte. The positions from earlier searches in that push have
already been removed. The bound counts positions checked for a delimiter.
End-of-input validation can read the remaining buffer once more. UTF-8
validation, copying, frame parsing, and transport latency are outside this
position count.

`decode_stream` retires the decoder after a parse error. The skip premise
applies to the buffer after a successful push and assumes that private error
state is never reused. The frame limit remains 1 MiB, including delimiters.
If a push contains a complete frame and then fails while decoding another
line, it returns the error without yielding the buffered frames from that
push. If a valid terminal frame arrives in a separate successful push,
`decode_stream` finishes before reading a later malformed piece. A single
push containing that terminal frame and a delimiter-terminated invalid
UTF-8 line still fails immediately. This is the existing boundary for
chunk equivalence on malformed input.

## Complete delimiter traces

The partition proof checks the decoder at `ad6afbfd5cae5776111c542d335cd9420664f1f9`.
Its source blob is `f0b49e800b85a05c5ba6de1d84a221ced5e4cc43`.

`every_partition_completes` gives a completed scan for every finite partition.
Each push removes one pending piece, including an empty one. Finish enters EOF.
A cut strictly reduces the buffer length.
`completed_partition_has_the_same_cuts` relates every completed scan to the
deterministic EOF scan of the concatenation.
The cuts record line lengths and delimiter widths in order. Both scans leave
the same unconsumed suffix. A cut found before EOF keeps its width under any
suffix. An empty push leaves EOF pending, so a CR can still join a later LF.
The examples check that join and a final lone CR separately.

These laws model byte classification and delimiter handling. Event equivalence
assumes the same raw input, deterministic frame handling, successful validation,
and the same terminal rules. The model permits a leftover suffix that the
Rust decoder rejects at finish.

Run the [client tests](../../crates/llm-client/src/tests.rs) to check all
three-piece byte splits of the mixed transcript and its lone-CR EOF variant,
including empty pieces. The original two-piece loop remains, and the wider
SSE and cumulative tests cover frame limits, terminal failures, and usage.

```bash
lean -j1 -DwarningAsError=true tools/lean/SseScan.lean
cargo test --locked -p llm-client --lib sse_decoder_
cargo test --locked -p llm-client --lib cumulative
```
