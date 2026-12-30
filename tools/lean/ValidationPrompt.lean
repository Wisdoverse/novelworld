import Init

namespace ValidationPrompt

inductive Observation (Value Validation Transport : Type) where
  | valid (value : Value)
  | rejected (error : Validation)
  | transport (error : Transport)
  | budget

inductive Outcome (Value Validation Transport : Type) where
  | value (value : Value)
  | invalid (error : Validation)
  | transport (error : Transport)
  | budget
  | incomplete
  deriving DecidableEq

inductive Effect (Prompt : Type) where
  | dispatch (prompt : Prompt)
  | warn
  deriving DecidableEq

structure Trace (Prompt Value Validation Transport : Type) where
  effects : List (Effect Prompt)
  outcome : Outcome Value Validation Transport
  formatted : List Prompt

def run (eager : Bool) (correct : Prompt → Validation → Prompt) (original : Prompt) :
    Nat → Prompt → List (Observation Value Validation Transport) →
      Trace Prompt Value Validation Transport
  | _, _, [] => ⟨[], .incomplete, []⟩
  | retries, prompt, event :: rest =>
    let send := [.dispatch prompt]
    match event with
    | .valid value => ⟨send, .value value, []⟩
    | .transport error => ⟨send, .transport error, []⟩
    | .budget => ⟨send, .budget, []⟩
    | .rejected error =>
      let warned := send ++ [.warn]
      match retries with
      | 0 => ⟨warned, .invalid error, if eager then [correct original error] else []⟩
      | n + 1 =>
        let next := correct original error
        let result := run eager correct original n next rest
        ⟨warned ++ result.effects, result.outcome, next :: result.formatted⟩

def observable (result : Trace Prompt Value Validation Transport) :=
  (result.effects, result.outcome)

theorem eager_lazy_trace (correct : Prompt → Validation → Prompt) (original prompt : Prompt)
    (retries : Nat) (script : List (Observation Value Validation Transport)) :
    observable (run true correct original retries prompt script) =
      observable (run false correct original retries prompt script) := by
  induction retries generalizing prompt script with
  | zero =>
    cases script with
    | nil => rfl
    | cons event rest => cases event <;> rfl
  | succ n ih =>
    cases script with
    | nil => rfl
    | cons event rest =>
      cases event with
      | valid value => rfl
      | transport error => rfl
      | budget => rfl
      | rejected error =>
        have same := ih (correct original error) rest
        unfold observable at same
        simp [run, observable]
        exact ⟨congrArg Prod.fst same, congrArg Prod.snd same⟩

def isDispatch : Effect Prompt → Bool
  | .dispatch _ => true
  | .warn => false

theorem dispatch_bound (eager : Bool) (correct : Prompt → Validation → Prompt)
    (original prompt : Prompt) (retries : Nat)
    (script : List (Observation Value Validation Transport)) :
    (run eager correct original retries prompt script).effects.countP isDispatch ≤ retries + 1 := by
  induction retries generalizing prompt script with
  | zero =>
    cases script with
    | nil => simp [run]
    | cons event rest => cases event <;> simp [run, List.countP_cons, isDispatch]
  | succ n ih =>
    cases script with
    | nil => simp [run]
    | cons event rest =>
      cases event with
      | rejected error =>
        have bound := ih (correct original error) rest
        simp [run, List.countP_cons, isDispatch]
        omega
      | valid value => simp [run, List.countP_cons, isDispatch]
      | transport error => simp [run, List.countP_cons, isDispatch]
      | budget => simp [run, List.countP_cons, isDispatch]

private def corrections (prompt : List Nat) (error : Nat) := prompt ++ [error]
private def failures : List (Observation Unit Nat Unit) :=
  [.rejected 1, .rejected 2, .rejected 3, .valid ()]

theorem final_failure :
    observable (run false corrections [0] 2 [0] failures) =
      ([.dispatch [0], .warn, .dispatch [0, 1], .warn, .dispatch [0, 2], .warn],
        .invalid 3) := by rfl

theorem unused_final_correction :
    (run true corrections [0] 2 [0] failures).formatted = [[0, 1], [0, 2], [0, 3]] ∧
    (run false corrections [0] 2 [0] failures).formatted = [[0, 1], [0, 2]] := by
  exact ⟨rfl, rfl⟩

example : corrections [0] 2 ≠ corrections (corrections [0] 1) 2 := by decide

end ValidationPrompt
