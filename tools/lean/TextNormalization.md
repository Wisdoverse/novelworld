# Document text normalization

Issue #965 changes the document adapter after format detection and decoding.
The [original adapter](https://github.com/Wisdoverse/novelworld/blob/3942a970180adb4b75faa85456f682ea75285710/services/novel-service/src/infrastructure/document.rs)
owns the behavior. The updated production prefix before the test module has
SHA-256 `1201ba084b49e7dc9204c4def42e8169ecd2e8fba6b73983f4170e7ba7d5356e`.

`TextNormalization.lean` treats CR, LF and NUL as distinct scalar tokens.
`line_breaks_skip_if_clean` justifies bypassing newline replacement when
no CR occurs. `clean_is_idempotent` proves that repeating newline
conversion and NUL removal leaves any already cleaned list unchanged.
`nul_first_changes_breaks` shows why a NUL between CR and LF must survive
until after newline conversion. `collapse_count_equals_flag` proves that
the original blank-line counter and the Boolean flag return the same list
for every list of right-trimmed lines and every starting count, with the
flag set exactly when that count is nonzero. `collapse_blanks_is_idempotent`
proves that a second pass with the same initial flag leaves the result
unchanged. The model assumes correct decoding into scalars, correct Unicode
whitespace classification, and an empty list for each blank line. It
abstracts over format detection, trimming itself and allocation.

Run `lean -j1 -DwarningAsError=true tools/lean/TextNormalization.lean`.
The adapter tests `text_normalization_matches_scalar_oracle` and
`text_normalization_retains_small_results_and_exact_upload_errors` exercise
public extraction, including Unicode trimming, interior indentation and a
bounded retained buffer after heavy compaction. These local checks cover
document extraction and do not measure an end-to-end import.
