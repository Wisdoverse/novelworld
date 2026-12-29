import Init

namespace OpsRestore

inductive StatusError where
  | inspectionFailed
  | dirty
  deriving DecidableEq

def cleanStatus (commandOk outputEmpty : Bool) : Option StatusError :=
  if !commandOk then some .inspectionFailed
  else if !outputEmpty then some .dirty
  else none

theorem clean_status_requires_success_and_empty (commandOk outputEmpty : Bool) :
    cleanStatus commandOk outputEmpty = none ↔ commandOk = true ∧ outputEmpty = true := by
  cases commandOk <;> cases outputEmpty <;> decide

-- The old output-only test sees an empty result from a failed inspection.
example : ∃ commandOk outputEmpty : Bool,
    outputEmpty = true ∧ cleanStatus commandOk outputEmpty = some .inspectionFailed := by
  exact ⟨false, true, by decide⟩

-- Commands are observed serially and any failure prevents the remaining calls.
def run {Step : Type} (ok : Step → Bool) : List Step → List Step × Option Step
  | [] => ([], none)
  | step :: rest =>
    if ok step then
      let (trace, failure) := run ok rest
      (step :: trace, failure)
    else ([step], some step)

theorem first_failure_stops_suffix {Step : Type} (ok : Step → Bool)
    (prior suffix : List Step) (failed : Step)
    (passed : ∀ step ∈ prior, ok step = true) (failure : ok failed = false) :
    run ok (prior ++ failed :: suffix) = (prior ++ [failed], some failed) := by
  induction prior with
  | nil => simp [run, failure]
  | cons step rest ih =>
    have headOk := passed step (by simp)
    have restOk : ∀ next ∈ rest, ok next = true := by
      intro next member
      exact passed next (by simp [member])
    simp [run, headOk, ih restOk]

inductive Stage where
  | stop
  | markerSync
  | databaseStart
  | migration
  deriving DecidableEq

def markedColdRestore : List Stage := [.stop, .markerSync, .databaseStart, .migration]

theorem migration_attempt_requires_ordered_success (ok : Stage → Bool)
    (attempted : Stage.migration ∈ (run ok markedColdRestore).1) :
    ok .stop = true ∧ ok .markerSync = true ∧ ok .databaseStart = true ∧
      (run ok markedColdRestore).1 = [.stop, .markerSync, .databaseStart, .migration] := by
  cases hs : ok .stop <;> cases hm : ok .markerSync <;>
    cases hd : ok .databaseStart <;> cases hg : ok .migration <;>
    simp_all [markedColdRestore, run]

end OpsRestore
