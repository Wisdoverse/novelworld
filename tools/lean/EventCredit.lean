import Init

namespace EventCredit

inductive Grade where
  | absent | part | complete
  deriving DecidableEq

structure Mapping where
  grade : Grade
  token : Option Nat

def tokens (rows : List Mapping) : List Nat := rows.filterMap Mapping.token

def roleValid (row : Mapping) : Bool :=
  if row.grade = .absent then row.token.isNone else row.token.isSome

def accepts (allowed : List Nat) (rows : List Mapping) : Bool :=
  rows.all roleValid &&
    (tokens rows).all (fun token => allowed.contains token) &&
    decide (tokens rows).Nodup

theorem token_conditions_iff (allowed : List Nat) (rows : List Mapping) :
    accepts allowed rows = true ↔
      (∀ row ∈ rows, row.grade = .absent ↔ row.token = none) ∧
      (∀ token ∈ tokens rows, token ∈ allowed) ∧ (tokens rows).Nodup := by
  have roles (row : Mapping) :
      roleValid row = true ↔ (row.grade = .absent ↔ row.token = none) := by
    cases row with
    | mk grade token => cases grade <;> cases token <;> simp [roleValid]
  simp [accepts, roles, and_assoc]

def completeCount (rows : List Mapping) : Nat :=
  rows.countP (fun row => decide (row.grade = .complete))

def partialCount (rows : List Mapping) : Nat :=
  rows.countP (fun row => decide (row.grade = .part))

theorem mapped_credit (rows : List Mapping) (roles : ∀ row ∈ rows, roleValid row = true) :
    (tokens rows).length = completeCount rows + partialCount rows := by
  induction rows with
  | nil => rfl
  | cons row rest ih =>
    have active := roles row (by simp)
    have tail := ih (fun selected member => roles selected (List.mem_cons_of_mem _ member))
    cases row with
    | mk grade token =>
      cases grade <;> cases token <;>
        simp_all [roleValid, tokens, completeCount, partialCount] <;> omega

def inversions : List Nat → Nat
  | [] => 0
  | first :: rest =>
    rest.countP (fun later => decide (later < first)) + inversions rest

def chronology (rows : List Mapping) : Nat := inversions (tokens rows)

example : completeCount [⟨.part, some 2⟩, ⟨.complete, some 1⟩] = 1 ∧
    chronology [⟨.part, some 2⟩, ⟨.complete, some 1⟩] = 1 := by decide

end EventCredit
