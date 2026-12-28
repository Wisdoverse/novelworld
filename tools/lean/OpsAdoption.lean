import Init

namespace OpsAdoption

def failureCodes : List String :=
  ["diagnostic_stop_timeout", "diagnostic_stop_inventory_invalid",
   "diagnostic_payers_still_running", "diagnostic_payer_inventory_unproven",
   "diagnostic_payer_stop_unproven", "diagnostic_stop_unproven",
   "diagnostic_command_bounds_invalid", "diagnostic_command_timeout",
   "diagnostic_command_output_oversized", "diagnostic_command_failed",
   "diagnostic_command_stop_unproven", "diagnostic_terminal_unproven",
   "diagnostic_metrics_receipts_unresolved", "diagnostic_metrics_missing",
   "diagnostic_metrics_invalid", "diagnostic_metrics_receipt_mismatch",
   "diagnostic_terminal_not_sealed", "diagnostic_terminal_evidence_failed",
   "metrics_collection_failed", "llm_metrics_invalid"]

def primaryCodes : List String :=
  ["release_phase_timing_invalid", "gateway_not_ready", "docker_image_failed",
   "docker_inspect_failed", "docker_inspect_invalid", "release_image_identity_mismatch",
   "unexpected_diagnostic_failure"]

inductive Snapshot where
  | initial | settings | restart | terminal
  deriving DecidableEq

def snapshots : List Snapshot := [.initial, .settings, .restart, .terminal]

structure Evidence where
  imageKeys : Option (List String) := none
  snapshotKeys : Option (List Snapshot) := none
  baseTimingFields : Option Nat := none
  payersStopped : Option Bool := none
  metricsReconciled : Option Bool := none
  existingStackUnchanged : Option Bool := none
  primaryCode : Option String := none

structure Observation where
  zero : Bool
  failures : Option (List String) := none
  evidence : Option Evidence := none

structure Report where
  zero : Bool
  baseImagesRecorded : Bool
  snapshotPresence : List Snapshot
  baseTimingsRecorded : Bool
  payersStopped : Bool
  metricsReconciled : Bool
  existingStackUnchanged : Bool
  failureFlags : List String
  primaryFlags : List String
  primaryUnclassified : Bool
  deriving DecidableEq

def report (observed : Observation) : Report :=
  let evidence := observed.evidence.getD {}
  let failed := observed.failures.getD []
  { zero := observed.zero
    baseImagesRecorded := (evidence.imageKeys.getD []).contains "base"
    snapshotPresence := snapshots.filter ((evidence.snapshotKeys.getD []).contains ·)
    baseTimingsRecorded := (evidence.baseTimingFields.getD 0) > 0
    payersStopped := evidence.payersStopped == some true
    metricsReconciled := evidence.metricsReconciled == some true
    existingStackUnchanged := evidence.existingStackUnchanged == some true
    failureFlags := failureCodes.filter (failed.contains ·)
    primaryFlags := primaryCodes.filter (fun code => evidence.primaryCode == some code)
    primaryUnclassified := evidence.primaryCode.any (fun code => !code.isEmpty && !primaryCodes.contains code) }

theorem failure_flags_match_exactly_the_allowlist (observed : Observation) (code : String) :
    code ∈ (report observed).failureFlags ↔
      code ∈ failureCodes ∧ code ∈ observed.failures.getD [] := by
  simp [report]

theorem primary_flag_requires_exact_code (observed : Observation) (code : String) :
    code ∈ (report observed).primaryFlags ↔
      code ∈ primaryCodes ∧ (observed.evidence.getD {}).primaryCode = some code := by
  simp [report]

theorem unrecognized_primary_code_emits_only_generic_primary_flag
    (zero : Bool) (failures : Option (List String)) (evidence : Evidence) (code : String)
    (primary : evidence.primaryCode = some code)
    (nonempty : code.isEmpty = false) (unknown : code ∉ primaryCodes) :
    let projected := report ⟨zero, failures, some evidence⟩
    projected.primaryUnclassified = true ∧ projected.primaryFlags = [] := by
  simp [report, primary, nonempty, List.filter_eq_nil_iff, unknown]
  intro other member same
  subst other
  exact unknown member

theorem missing_evidence_never_asserts_success_flags (zero : Bool) (failures : Option (List String)) :
    let projected := report ⟨zero, failures, none⟩
    projected.payersStopped = false ∧ projected.metricsReconciled = false ∧
    projected.existingStackUnchanged = false ∧ projected.snapshotPresence = [] ∧
    projected.primaryFlags = [] ∧ projected.primaryUnclassified = false := by
  simp [report, snapshots, primaryCodes]

structure Failure where
  stage : String
  code : String
  deriving DecidableEq

structure Recorded where
  primary : Option Failure := none
  codes : List String := []

def recordFailure (recorded : Recorded) (failure : Failure) : Recorded :=
  { primary := recorded.primary.or (some failure)
    codes := if failure.code ∈ recorded.codes then recorded.codes else recorded.codes ++ [failure.code] }

private theorem existing_primary_stays (recorded : Recorded) (later : List Failure)
    (present : recorded.primary = some first) :
    (later.foldl recordFailure recorded).primary = some first := by
  induction later generalizing recorded with
  | nil => exact present
  | cons failure later ih =>
    exact ih (recordFailure recorded failure) (by simp [recordFailure, present])

theorem appended_failures_preserve_primary (history later : List Failure)
    (present : (history.foldl recordFailure {}).primary = some first) :
    ((history ++ later).foldl recordFailure {}).primary = some first := by
  rw [List.foldl_append]
  exact existing_primary_stays _ later present

private theorem recorded_code_membership (history : List Failure) (recorded : Recorded)
    (code : String) :
    code ∈ (history.foldl recordFailure recorded).codes ↔
      code ∈ recorded.codes ∨ code ∈ history.map Failure.code := by
  induction history generalizing recorded with
  | nil => simp
  | cons failure history ih =>
    simp only [List.foldl_cons, ih, List.map_cons, List.mem_cons]
    by_cases duplicate : failure.code ∈ recorded.codes
    · simp only [recordFailure, ite_eq_left duplicate]
      constructor
      · rintro (old | later)
        · exact Or.inl old
        · exact Or.inr (Or.inr later)
      · rintro (old | same | later)
        · exact Or.inl old
        · exact Or.inl (same ▸ duplicate)
        · exact Or.inr later
    · simp [recordFailure, duplicate, or_assoc]

def reportHistory (zero : Bool) (history : List Failure) : Report :=
  let recorded := history.foldl recordFailure {}
  report ⟨zero, some recorded.codes, some { primaryCode := recorded.primary.map Failure.code }⟩

theorem metric_flag_matches_history (history : List Failure) (zero : Bool) (code : String)
    (allowed : code ∈ failureCodes) :
    code ∈ (reportHistory zero history).failureFlags ↔ code ∈ history.map Failure.code := by
  simp [reportHistory, failure_flags_match_exactly_the_allowlist, recorded_code_membership, allowed]

example :
    let gateway : Failure := ⟨"readiness", "gateway_not_ready"⟩
    let metric : Failure := ⟨"cleanup", "diagnostic_metrics_missing"⟩
    let forward := reportHistory true [gateway, metric]
    let reversed := reportHistory true [metric, gateway, metric]
    forward.primaryFlags = ["gateway_not_ready"] ∧ reversed.primaryUnclassified = true ∧
      forward.failureFlags = reversed.failureFlags := by decide

def stagesRecorded : Evidence :=
  { imageKeys := some ["base"], snapshotKeys := some snapshots, baseTimingFields := some 1 }

example : let sampled := report ⟨false, none, some
    { stagesRecorded with metricsReconciled := some false, primaryCode := some "gateway_not_ready" }⟩
    sampled.baseImagesRecorded = true ∧ sampled.snapshotPresence = snapshots ∧
    sampled.baseTimingsRecorded = true ∧ sampled.metricsReconciled = false ∧
    sampled.primaryFlags = ["gateway_not_ready"] := by decide
example : (report ⟨false, some ["diagnostic_command_timeout"], none⟩).failureFlags =
    ["diagnostic_command_timeout"] := by decide
example : (report ⟨true, some ["diagnostic_command_timeout extra"],
    some { primaryCode := some "unrecognized_code" }⟩).failureFlags = [] := by decide
example : (report ⟨true, none, some { primaryCode := some "unrecognized_code" }⟩).primaryUnclassified =
    true := by decide

end OpsAdoption
