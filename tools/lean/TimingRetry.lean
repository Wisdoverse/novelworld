import Init

namespace NovelWorld.TimingRetry

inductive Path where
  | ordinaryChat | streamingSetup | embedding
  deriving DecidableEq

inductive Failure where
  | http (status : Nat) (retryAfterSeconds : Option Nat)
  | other
  deriving DecidableEq

inductive Decision where
  | wait (seconds : Nat)
  | returnError
  | evidenceError
  deriving DecidableEq

def delay (attempt : Nat) (header : Option Nat) : Nat :=
  match header with
  | some seconds => min seconds 120
  | none => if attempt = 0 then 1 else if attempt = 1 then 2 else 4

def retry (path : Path) (budgeted : Bool) (attempt : Nat) : Failure → Decision
  | .http status header =>
    if attempt < 3 ∧ (status = 429 ∨ 500 ≤ status) then .wait (delay attempt header)
    else .returnError
  | .other =>
    if path = .embedding ∧ budgeted = true then .evidenceError
    else if attempt < 3 then .wait (delay attempt none) else .returnError

theorem delay_cap (attempt : Nat) (header : Option Nat) : delay attempt header ≤ 120 := by
  cases header with
  | some seconds => exact Nat.min_le_right seconds 120
  | none =>
    by_cases zero : attempt = 0
    · simp [delay, zero]
    · by_cases one : attempt = 1 <;> simp [delay, zero, one]

theorem eligible_http_retry (path : Path) (budgeted : Bool)
    (attempt status seconds : Nat) (header : Option Nat)
    (h : retry path budgeted attempt (.http status header) = .wait seconds) :
    attempt < 3 ∧ (status = 429 ∨ 500 ≤ status) ∧ seconds ≤ 120 := by
  by_cases eligible : attempt < 3 ∧ (status = 429 ∨ 500 ≤ status)
  · simp [retry, eligible] at h
    exact ⟨eligible.1, eligible.2, h ▸ delay_cap attempt header⟩
  · simp [retry, eligible] at h

theorem exhausted (path : Path) (budgeted : Bool) (status : Nat) (header : Option Nat) :
    retry path budgeted 3 (.http status header) = .returnError := by
  simp [retry]

theorem no_fourth_retry (path : Path) (budgeted : Bool) (failure : Failure)
    {attempt seconds : Nat} (h : retry path budgeted attempt failure = .wait seconds) :
    attempt < 3 := by
  cases failure with
  | http status header => exact (eligible_http_retry path budgeted attempt status seconds header h).1
  | other =>
    by_cases eligible : attempt < 3
    · exact eligible
    · by_cases evidence : path = .embedding ∧ budgeted = true <;>
        simp [retry, evidence, eligible] at h

inductive Poll where
  | pending | dispatch | timeout | overrunPossible
  deriving DecidableEq

-- The timeout observes a pending child. A ready child can advance inside the same poll.
def sleepPoll (deadline wake now : Nat) : Poll :=
  if now < wake then
    if now < deadline then .pending else .timeout
  else if now < deadline then .dispatch else .overrunPossible

theorem dispatch_before_original_deadline {deadline wake now : Nat}
    (h : sleepPoll deadline wake now = .dispatch) : wake ≤ now ∧ now < deadline := by
  unfold sleepPoll at h
  split at h
  · split at h <;> contradiction
  · rename_i slept
    split at h
    · rename_i timely
      exact ⟨Nat.le_of_not_gt slept, timely⟩
    · contradiction

theorem deadline_while_sleep_pending {deadline wake now : Nat}
    (pending : now < wake) (expired : deadline ≤ now) :
    sleepPoll deadline wake now = .timeout := by
  simp [sleepPoll, pending, Nat.not_lt.mpr expired]

example : List.map (fun n => retry .streamingSetup false n (.http 503 none)) [0, 1, 2, 3] =
    [.wait 1, .wait 2, .wait 4, .returnError] := by decide

example : retry .ordinaryChat false 0 (.http 429 (some 0)) = .wait 0 ∧
    retry .embedding true 1 (.http 599 (some 121)) = .wait 120 ∧
    retry .streamingSetup false 0 (.http 499 (some 1)) = .returnError := by decide

example : retry .streamingSetup false 0 .other = .wait 1 ∧
    retry .embedding true 0 .other = .evidenceError := by decide

-- A late poll sees a ready child and an expired timeout. No strict deadline follows.
example : sleepPoll 300 299 301 = .overrunPossible := by decide

-- A ready sleep still leaves the exhausted allowance decision to the chat loop.
def guardedSleepPoll (budgeted allowanceExhausted : Bool) (deadline wake now : Nat) :
    Option Poll :=
  if now < wake then some (sleepPoll deadline wake now)
  else if allowanceExhausted then none
  else if budgeted then some (sleepPoll deadline wake now)
  else if now < deadline then some .dispatch else some .timeout

theorem ordinary_ready_retry_at_expiry {deadline wake now : Nat}
    (ready : wake ≤ now) (expired : deadline ≤ now) :
    guardedSleepPoll false false deadline wake now = some .timeout := by
  simp [guardedSleepPoll, Nat.not_lt.mpr ready, Nat.not_lt.mpr expired]

theorem ordinary_ready_retry_before_expiry {deadline wake now : Nat}
    (ready : wake ≤ now) (timely : now < deadline) :
    guardedSleepPoll false false deadline wake now = some .dispatch := by
  simp [guardedSleepPoll, Nat.not_lt.mpr ready, timely]

theorem ready_retry_preserves_allowance (budgeted : Bool) {deadline wake now : Nat}
    (ready : wake ≤ now) :
    guardedSleepPoll budgeted true deadline wake now = none := by
  simp [guardedSleepPoll, Nat.not_lt.mpr ready]

theorem budgeted_retry_with_allowance_preserves_poll (deadline wake now : Nat) :
    guardedSleepPoll true false deadline wake now = some (sleepPoll deadline wake now) := by
  by_cases pending : now < wake <;> simp [guardedSleepPoll, pending]

example : guardedSleepPoll false false 250 250 250 = some .timeout := by decide
example : guardedSleepPoll false true 250 1000 1002 = none := by decide
example : guardedSleepPoll true false 250 1000 1002 = some .overrunPossible := by decide

-- Integer samples stand for exact microseconds. Reporting is separate from admission.
def projectionObservation (report : Nat → Nat) (deadline observed : Nat)
    (saved : Bool) : Option Nat :=
  if saved && decide (observed ≤ deadline) then some (report observed) else none

theorem projectionObservation_accepts_iff {convert : Nat → Nat}
    {deadline observed report : Nat} {saved : Bool} :
    projectionObservation convert deadline observed saved = some report ↔
      saved = true ∧ observed ≤ deadline ∧ convert observed = report := by
  cases saved <;> by_cases timely : observed ≤ deadline <;>
    simp [projectionObservation, timely]

example : (90000400 + 500) / 1000 = 90000 ∧
    projectionObservation (fun sample => (sample + 500) / 1000) 90000000 90000400 true = none :=
  by decide

end NovelWorld.TimingRetry
