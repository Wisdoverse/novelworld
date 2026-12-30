import Init

namespace ChapterSplit

def afterLF : List Char → Nat → List Nat
  | [], _ => []
  | c :: rest, index =>
    if c = '\n' then (index + 1) :: afterLF rest (index + 1)
    else afterLF rest (index + 1)

theorem one_line_start (text : List Char) (index : Nat) (noLF : '\n' ∉ text) :
    index :: afterLF text index = [index] := by
  induction text generalizing index with
  | nil => rfl
  | cons c rest ih =>
    have notLF : c ≠ '\n' := fun same => noLF (same ▸ List.mem_cons_self)
    have restNoLF : '\n' ∉ rest := fun member => noLF (List.mem_cons_of_mem _ member)
    rw [afterLF, ite_eq_right notLF]
    exact congrArg (List.cons index) (List.cons.inj (ih (index + 1) restNoLF)).2

theorem two_marker_occurrences (marker : Char) (before first between second after : List Char)
    (inFirst : marker ∈ first) (inSecond : marker ∈ second) :
    2 ≤ (before ++ first ++ between ++ second ++ after).count marker := by
  have firstCount := List.count_pos_iff.mpr inFirst
  have secondCount := List.count_pos_iff.mpr inSecond
  simp only [List.count_append]
  omega

def retainAndNumber (keep : α → Bool) : List α → Nat → List (Nat × α)
  | [], _ => []
  | x :: xs, next =>
    if keep x then (next, x) :: retainAndNumber keep xs (next + 1)
    else retainAndNumber keep xs next

theorem retained_order (keep : α → Bool) (xs : List α) (next : Nat) :
    (retainAndNumber keep xs next).map Prod.snd = xs.filter keep := by
  induction xs generalizing next with
  | nil => rfl
  | cons x xs ih =>
    cases h : keep x <;> simp [retainAndNumber, h, ih]

theorem retained_numbers (keep : α → Bool) (xs : List α) (next : Nat) :
    (retainAndNumber keep xs next).map Prod.fst = List.range' next (xs.filter keep).length := by
  induction xs generalizing next with
  | nil => rfl
  | cons x xs ih =>
    cases h : keep x <;> simp [retainAndNumber, h, ih, List.range'_succ]

def chunks (size : Nat) (positive : 0 < size) (xs : List α) : List (List α) :=
  match xs with
  | [] => []
  | x :: rest => (x :: rest).take size :: chunks size positive ((x :: rest).drop size)
termination_by xs.length
decreasing_by simp; omega

example : chunks 2 (by decide) ['é', '界', '🎉'] = [['é', '界'], ['🎉']] := by
  simp [chunks, List.take, List.drop]

theorem chunks_reconstruct (size : Nat) (positive : 0 < size) (xs : List α) :
    (chunks size positive xs).flatten = xs := by
  cases xs with
  | nil => simp [chunks]
  | cons x rest =>
    rw [chunks]
    change (x :: rest).take size ++ (chunks size positive ((x :: rest).drop size)).flatten =
      x :: rest
    rw [chunks_reconstruct size positive ((x :: rest).drop size), List.take_append_drop]
termination_by xs.length
decreasing_by simp; omega

theorem chunks_bounded (size : Nat) (positive : 0 < size) (xs : List α) :
    ∀ chunk ∈ chunks size positive xs, 0 < chunk.length ∧ chunk.length ≤ size := by
  cases xs with
  | nil => simp [chunks]
  | cons x rest =>
    rw [chunks]
    intro chunk member
    rcases List.mem_cons.mp member with rfl | inTail
    · simp [List.length_take]
      omega
    · exact chunks_bounded size positive ((x :: rest).drop size) chunk inTail
termination_by xs.length
decreasing_by simp; omega

private theorem encoded_bytes_at_most_four_per_scalar (widths : List Nat)
    (bounded : ∀ width ∈ widths, width ≤ 4) :
    widths.sum ≤ 4 * widths.length := by
  induction widths with
  | nil => simp
  | cons width rest ih =>
    have head := bounded width (by simp)
    have tail := ih (fun w mem => bounded w (by simp [mem]))
    simp only [List.sum_cons, List.length_cons]
    omega

/-- Each list entry is the encoded width of one scalar in a trimmed section. -/
theorem borrowed_cutoff (widths : List Nat) (bounded : ∀ width ∈ widths, width ≤ 4) :
    (400 < widths.sum ∨ widths[100]?.isSome = true) ↔ 100 < widths.length := by
  have cap := encoded_bytes_at_most_four_per_scalar widths bounded
  by_cases long : 100 < widths.length
  · simp [long]
  · have bytes : ¬400 < widths.sum := by omega
    simp [long, bytes]

def windows (eof start : Nat) : List Nat → List (Nat × Nat)
  | [] => [(start, eof)]
  | next :: rest => (start, next) :: windows eof next rest

theorem windows_eq_adjacent (eof start : Nat) (rest : List Nat) :
    windows eof start rest = (start :: rest).zip (rest ++ [eof]) := by
  induction rest generalizing start with
  | nil => rfl
  | cons next rest ih => simp [windows, ih]

def headingRule (keep : (Nat × Nat) → Bool) (eof : Nat) :
    List Nat → Option (List (Nat × Nat))
  | first :: second :: rest => some ((windows eof first (second :: rest)).filter keep)
  | _ => none

theorem headingRule_wins_iff_two (keep : (Nat × Nat) → Bool) (eof : Nat)
    (starts : List Nat) : (headingRule keep eof starts).isSome = true ↔ 2 ≤ starts.length := by
  cases starts with
  | nil => simp [headingRule]
  | cons first tail =>
    cases tail with
    | nil => simp [headingRule]
    | cons second rest => simp [headingRule]

example : headingRule (fun _ => false) 20 [0, 10] = some [] := by decide

end ChapterSplit
