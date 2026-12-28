import Init

namespace HistoryChatAttempt

structure Attempt where
  reference : Nat
  turnId : Nat
  deriving DecidableEq

inductive Event where
  | delta (text : String)
  | transportRetry
  | done (turnId : Nat)
  | error
  | installCancel (handle : Nat)

structure Continuation where
  attempt : Attempt
  event : Event

structure Session where
  active : Option Attempt := none
  text : String := ""
  replies : List String := []
  failed : Bool := false
  cancel : Option Nat := none
  deriving DecidableEq

def start (session : Session) (attempt : Attempt) : Session :=
  { session with active := some attempt, text := "", failed := false, cancel := none }

def write (session : Session) (continuation : Continuation) : Session :=
  match continuation.event with
  | .delta text => { session with text := session.text ++ text }
  | .transportRetry => { session with text := "" }
  | .done turnId =>
    if turnId = continuation.attempt.turnId then
      { active := none, replies := session.replies ++ [session.text] }
    else session
  | .error => { session with active := none, text := "", failed := true, cancel := none }
  | .installCancel handle => { session with cancel := some handle }

def step (session : Session) (continuation : Continuation) : Session :=
  if session.active = some continuation.attempt then write session continuation else session

theorem stale_callback_is_inert (stale : session.active ≠ some continuation.attempt) :
    step session continuation = session := by
  simp [step, stale]

theorem stale_history_is_inert (session : Session) (history : List Continuation)
    (stale : ∀ continuation ∈ history, session.active ≠ some continuation.attempt) :
    history.foldl step session = session := by
  induction history with
  | nil => rfl
  | cons continuation later ih =>
    rw [List.foldl_cons, stale_callback_is_inert (stale continuation (by simp))]
    exact ih (fun pending member => stale pending (by simp [member]))

theorem wrong_turn_completion_is_inert (session : Session) (attempt : Attempt)
    (wrong : received ≠ attempt.turnId) :
    step session ⟨attempt, .done received⟩ = session := by
  by_cases owns : session.active = some attempt <;> simp [step, write, owns, wrong]

/-- The prior guard admitted this callback when the explicit retry reused its key. -/
def keyOnlyStep (session : Session) (continuation : Continuation) : Session :=
  if session.active.map Attempt.turnId = some continuation.attempt.turnId then
    write session continuation
  else session

example :
    let first : Attempt := ⟨0, 7⟩
    let retry : Attempt := ⟨1, 7⟩
    let session := start {} retry
    let old := ⟨first, .delta "old "⟩
    let fresh := [⟨retry, .delta "new"⟩, ⟨retry, .done 7⟩]
    (fresh.foldl step (keyOnlyStep session old)).replies = ["old new"] ∧
      (fresh.foldl step (step session old)).replies = ["new"] := by decide

example :
    let first : Attempt := ⟨0, 7⟩
    let retry : Attempt := ⟨1, 7⟩
    let session := step (start {} retry) ⟨retry, .delta "new"⟩
    (step session ⟨first, .transportRetry⟩).text = "new" := by decide

end HistoryChatAttempt
