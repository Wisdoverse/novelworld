import Init

namespace TextNormalization

inductive Scalar where
  | cr | lf | nul | text (value : Char)
  deriving DecidableEq

def lineBreaks : List Scalar → List Scalar
  | .cr :: .lf :: rest => .lf :: lineBreaks rest
  | .cr :: rest => .lf :: lineBreaks rest
  | scalar :: rest => scalar :: lineBreaks rest
  | [] => []

def removeNul (input : List Scalar) : List Scalar :=
  input.filter (· != .nul)

def clean (input : List Scalar) : List Scalar :=
  removeNul (lineBreaks input)

theorem line_breaks_remove_cr (input : List Scalar) : .cr ∉ lineBreaks input := by
  fun_induction lineBreaks input <;> simp_all [eq_comm]

theorem line_breaks_skip_if_clean (input : List Scalar) (noCr : .cr ∉ input) :
    lineBreaks input = input := by
  fun_induction lineBreaks input <;> simp_all

theorem clean_is_idempotent (input : List Scalar) : clean (clean input) = clean input := by
  have noCr : .cr ∉ clean input := by
    simp only [clean, removeNul, List.mem_filter]
    exact fun mem => line_breaks_remove_cr input mem.1
  unfold clean at *
  rw [line_breaks_skip_if_clean _ noCr]
  simp [removeNul, List.filter_filter]

theorem nul_first_changes_breaks :
    clean [.cr, .nul, .lf] = [.lf, .lf] ∧
    lineBreaks (removeNul [.cr, .nul, .lf]) = [.lf] := by
  decide

def collapseBlanks (previousBlank : Bool) : List (List α) → List (List α)
  | [] => []
  | [] :: rest =>
    if previousBlank then collapseBlanks true rest else [] :: collapseBlanks true rest
  | (head :: tail) :: rest => (head :: tail) :: collapseBlanks false rest

def collapseWithCount (count : Nat) : List (List α) → List (List α)
  | [] => []
  | [] :: rest =>
    let next := count + 1
    if next > 1 then collapseWithCount next rest else [] :: collapseWithCount next rest
  | (head :: tail) :: rest => (head :: tail) :: collapseWithCount 0 rest

theorem collapse_count_equals_flag (lines : List (List α)) (count : Nat) :
    collapseWithCount count lines = collapseBlanks (decide (count ≠ 0)) lines := by
  induction lines generalizing count with
  | nil => rfl
  | cons line rest ih =>
    cases line <;> cases count <;> simp [collapseWithCount, collapseBlanks, ih]

theorem collapse_blanks_is_idempotent (lines : List (List α)) (previousBlank : Bool) :
    collapseBlanks previousBlank (collapseBlanks previousBlank lines) =
      collapseBlanks previousBlank lines := by
  induction lines generalizing previousBlank with
  | nil => rfl
  | cons line rest ih =>
    cases line <;> cases previousBlank <;> simp [collapseBlanks, ih]

end TextNormalization
